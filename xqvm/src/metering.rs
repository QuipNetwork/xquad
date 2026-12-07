// Copyright (C) 2026 Postquant Labs Incorporated
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Execution cost units and the functions that count them.
//!
//! The VM meters execution in *steps*. A step is not an instruction: it is a
//! unit of work, and no operation is charged fewer steps than it costs. The
//! older constants are ratios to one `NOP` dispatch; the lookup and indexed
//! write constants, and `MODEL_QUAD_TERM_STEPS`, are calibrated against the
//! runtime's per-step price, about nine `NOP`s. In that unit the older ones
//! are expected to overcharge; only `GRID_CELL_STEPS` was re-measured
//! (`spec/xqvm/METERING.md`, "What a Step Is"). Every
//! instruction pays [`BASE_STEPS`](crate::metering::BASE_STEPS) before
//! dispatch; the opcodes whose work scales with data the program controls --
//! evaluating a model, expanding a constraint, copying a register -- charge
//! the extra units counted here before they do that work.
//!
//! Without this, a single `ENERGY` over a model the program built itself
//! costs one step and an embedder pricing `WeightPerStep * steps` underprices
//! it without bound.
//!
//! The constants are consensus-visible: `spec/xqvm/METERING.md` specifies
//! them normatively, and `tests/metering_spec.rs` checks them against its
//! constants table. Changing one is a breaking change to observable
//! behaviour.

use crate::RegVal;

/// Cost of dispatching one instruction, charged before every dispatch.
///
/// The older constants are ratios to one `NOP` dispatch; the newer ones are
/// priced against the runtime's per-step price. The nanosecond figure it was
/// calibrated from is recorded in `spec/xqvm/METERING.md`, which is the
/// single place that measurement table lives.
pub const BASE_STEPS: u64 = 1;

/// Cost of writing one coefficient into a model's sparse map.
///
/// Calibrated against the read-modify-write form (`add_linear`/`add_quad`, a
/// lookup plus an insert), not the insert-only `set_*` form: every
/// constraint expansion writes through the read-modify-write path, so the
/// cheaper form would underprice exactly the opcodes that write the most
/// coefficients.
pub const COEFF_WRITE_STEPS: u64 = 13;

/// Cost of accumulating one model term into a Hamiltonian energy.
pub const MODEL_TERM_STEPS: u64 = 1;

/// Cost of reading one cell of a grid's linear surface.
///
/// `ROWSUM`, `COLSUM`, `ROWFIND` and `COLFIND` walk a whole row or column,
/// one lookup per cell, and the extent is program-controlled: `RESIZE`
/// bounds `rows * cols` by the register's declared size, which is an
/// allocation bound and not a work-per-step bound. Calibrated against the
/// model surface -- a sparse-map lookup -- rather than the sample surface's
/// vec index, so the constant is not cheaper than the dearer of the two
/// surfaces it prices. A scan of a model pays at least
/// [`MODEL_LOOKUP_STEPS`], the price of a lone descent.
pub const GRID_CELL_STEPS: u64 = 3;

/// Extra cost of one model linear-coefficient read: `GETLINE` on a model, a
/// sparse-map lookup. A single lookup is priced as the worst a program can make
/// it -- a dependent chain, each read's result the next read's index, over a
/// model just under the validator's 1 MiB calibration budget -- which no
/// prefetch or overlap can hide. Calibrated from that benchmark on the
/// reference machine (the validator's `execute_model_getline_chain`,
/// `quip-validator@0cc95c2`): the link's measured cost less its program load
/// (one instruction at the embedder's per-byte price), 99.2 ns, with 25%
/// headroom at the per-step price (29.50 ns),
/// `ceil(1.25 * 99,175 ps / 29,504 ps) = 5` steps with the base step (W3-008),
/// raised to 6 by the cache margin below. A grid scan's cells
/// (`GRID_CELL_STEPS`) are independent, so the CPU overlaps their misses; a
/// one-cell scan has nothing to overlap with, so a scan of a model is charged
/// at least this constant.
///
/// The cache margin, for validators whose L3 or memory is slower than the
/// reference machine's: a one-line read of a vec or a sample's assignment
/// charges at least 2 steps in all (`VEC_LOOKUP_STEPS` at least 1), and a
/// descent of a model's `BTreeMap` (`GETLINE`, `GETQUAD` on a model) charges
/// one step above the rule. A model's tree at that budget is about 0.7 MiB,
/// past even the reference machine's 512 KiB L2, so its four to six dependent
/// cache lines a lookup already come from L3 or memory there, and a validator
/// whose L3 or memory is slower pays more for each; at the rule alone `GETLINE`
/// would keep only 48 ns of headroom.
///
/// Literals, so `tests/metering_spec.rs` reads them against the spec table.
pub const MODEL_LOOKUP_STEPS: u64 = 5;

/// Extra cost of one model quadratic-coefficient read: `GETQUAD`, a lookup
/// keyed by a pair. Calibrated as `MODEL_LOOKUP_STEPS` (the validator's
/// `execute_model_getquad_chain`, `quip-validator@0cc95c2`: 115.5 ns a lookup
/// after its `PUSH` and program load):
/// `ceil(1.25 * 115,530 ps / 29,504 ps) = 5` steps with the base step by the
/// rule, 6 in all for two reasons: the cache margin's step above the rule for a
/// model descent (see `MODEL_LOOKUP_STEPS`), and a thin margin -- the rule's
/// 4.895 sits 2% inside 5, and the bench under-represents the lookup: its
/// `PUSH` is credited at a bare step, its keys resolve on their first
/// component, and its model holds 16,379 pairs of the 21,845 the budget allows.
pub const MODEL_QUAD_LOOKUP_STEPS: u64 = 5;

/// Extra cost of one indexed read of a vec: `VECGET` on a `vec<int>`, and
/// `GETLINE` on a sample's assignment. Calibrated as `MODEL_LOOKUP_STEPS` (the
/// validator's `execute_vecget_chain` and `execute_sample_getline_chain`,
/// `quip-validator@0cc95c2`: 21.5 and 21.8 ns a read):
/// `ceil(1.25 * 21,849 ps / 29,504 ps) = 1` step with the base step, raised to
/// 2 by the one-step minimum.
pub const VEC_LOOKUP_STEPS: u64 = 1;

/// Extra cost of one indexed write into a vec: `VECSET` on a `vec<int>`, and
/// `SETLINE` or `ADDLINE` on a sample's assignment (W3-008). Calibrated from
/// writes at independent scattered indices over a structure just under the
/// validator's 1 MiB calibration budget (the validator's
/// `execute_vecset_scattered`, `execute_sample_setline_scattered` and
/// `execute_sample_addline_scattered`, `quip-validator@0cc95c2`: 37.8, 44.8 and
/// 51.3 ns a write after the link's two `PUSH`es and program load), priced at
/// the dearest, `ADDLINE`'s: `ceil(1.25 * 51,325 ps / 29,504 ps) = 3` steps
/// with the base step.
pub const VEC_WRITE_STEPS: u64 = 2;

/// Cost of one quadratic term in `ENERGY`, which reads the sample at both of
/// the term's variables (W3-008). Calibrated from `ENERGY` over a model of only
/// quadratic terms whose reads scatter across a sample at the validator's 1 MiB
/// calibration budget (the validator's `execute_energy_scattered` and
/// `execute_energy_sparse`, `quip-validator@0cc95c2`: 14.5 and 14.1 ns a term):
/// `ceil(1.25 * 14,524 ps / 29,504 ps) = 1` step, as a linear term
/// (`MODEL_TERM_STEPS`).
pub const MODEL_QUAD_TERM_STEPS: u64 = 1;

/// Cost of writing one element of a sample buffer.
pub const SAMPLE_COPY_STEPS: u64 = 1;

/// Cost of copying one `i64` out of a vec.
pub const ELEMENT_COPY_STEPS: u64 = 1;

/// Worst-case cost of an equality expansion over `n` terms: one linear term
/// per index and one quadratic term per unordered pair.
///
/// Saturating throughout, so an `n` large enough to overflow the pair count
/// yields `u64::MAX` and is refused by the budget rather than wrapping into
/// a small charge. Repeated indices collide on one map key, so an expansion
/// can write fewer entries than it is charged for: this bounds the work, it
/// does not measure it.
#[must_use]
pub fn equality_expansion_steps(n: u64) -> u64 {
    let pairs = n.saturating_mul(n.saturating_sub(1)) / 2;
    n.saturating_add(pairs).saturating_mul(COEFF_WRITE_STEPS)
}

/// Cost of evaluating a model with `linear` nonzero linear and `quadratic`
/// nonzero quadratic coefficients against a sample of `sample_len` values.
///
/// The charge has two parts: a step per sample element and a step per term
/// accumulated. Only the second is work: `ENERGY` reads the sample at each
/// term's variables, not at every element, so the per-element part is a
/// conservative charge. Every multiplication and addition saturates.
#[must_use]
pub fn model_eval_steps(sample_len: u64, linear: u64, quadratic: u64) -> u64 {
    sample_len
        .saturating_mul(SAMPLE_COPY_STEPS)
        .saturating_add(linear.saturating_mul(MODEL_TERM_STEPS))
        .saturating_add(quadratic.saturating_mul(MODEL_QUAD_TERM_STEPS))
}

/// Cost of copying a register value.
///
/// Scalars are free: the copy is a machine word. Everything else is charged
/// for what it actually holds, because cloning a model clones its
/// coefficient maps.
///
/// `spec/xqvm/METERING.md` states the [`RegVal::VecXqmx`] case recursively,
/// as the sum of this function over the elements. The fold below inlines the
/// [`RegVal::Model`] arm instead, which is equivalent here because
/// [`RegVal::VecXqmx`] holds `XqmxModel` values and so cannot contain a
/// sample. An implementation whose vec elements can be samples must recurse.
#[must_use]
pub fn value_copy_steps(value: &RegVal) -> u64 {
    match value {
        RegVal::Unset | RegVal::Int(_) => 0,
        RegVal::VecInt(v) => widen(v.len()).saturating_mul(ELEMENT_COPY_STEPS),
        RegVal::Sample(s) => widen(s.values.len()).saturating_mul(SAMPLE_COPY_STEPS),
        RegVal::Model(m) => widen(m.linear_len().saturating_add(m.quadratic_len()))
            .saturating_mul(COEFF_WRITE_STEPS),
        RegVal::VecXqmx(v) => v.iter().fold(0u64, |acc, m| {
            let terms = widen(m.linear_len().saturating_add(m.quadratic_len()));
            acc.saturating_add(terms.saturating_mul(COEFF_WRITE_STEPS))
        }),
    }
}

/// Widen a length to the charge width, saturating rather than truncating on
/// a 128-bit target. Matches `charge_variables`.
///
/// Public because `vm.rs` computes charge sizes from `usize` lengths at every
/// call site and must widen them the same way.
#[must_use]
pub fn widen(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Domain, RegVal, XqmxModel, XqmxSample};

    #[test]
    fn expansion_charges_every_term_and_every_pair() {
        // n linear terms and one quadratic term per unordered pair, the same
        // worst case `equality_expansion_bytes` charges for.
        assert_eq!(equality_expansion_steps(0), 0);
        assert_eq!(equality_expansion_steps(1), COEFF_WRITE_STEPS);
        assert_eq!(equality_expansion_steps(4), 10 * COEFF_WRITE_STEPS);
    }

    #[test]
    fn expansion_saturates_rather_than_wrapping() {
        // An n large enough to overflow the pair count must price out, not
        // wrap into a charge the program can afford.
        assert_eq!(equality_expansion_steps(u64::MAX), u64::MAX);
    }

    #[test]
    fn model_eval_charges_the_copy_and_every_term() {
        assert_eq!(
            model_eval_steps(8, 3, 2),
            8 * SAMPLE_COPY_STEPS + 3 * MODEL_TERM_STEPS + 2 * MODEL_QUAD_TERM_STEPS
        );
    }

    #[test]
    fn copying_a_scalar_is_free_and_copying_a_model_is_not() {
        assert_eq!(value_copy_steps(&RegVal::Unset), 0);
        assert_eq!(value_copy_steps(&RegVal::Int(7)), 0);
        assert_eq!(
            value_copy_steps(&RegVal::VecInt(vec![1, 2, 3])),
            3 * ELEMENT_COPY_STEPS
        );
        assert_eq!(
            value_copy_steps(&RegVal::Sample(XqmxSample::new(Domain::Binary, vec![0; 5]))),
            5 * SAMPLE_COPY_STEPS
        );

        let mut m = XqmxModel::new(Domain::Binary, 4);
        m.set_linear(0, 1);
        m.set_quad(1, 2, 3);
        assert_eq!(value_copy_steps(&RegVal::Model(m)), 2 * COEFF_WRITE_STEPS);
    }
}
