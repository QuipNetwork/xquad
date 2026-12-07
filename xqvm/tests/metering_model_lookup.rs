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

//! W3-008 (QUI-2543): a single lookup into a register structure is charged
//! what a dependent chain of them costs on the reference machine, with 25%
//! headroom and at least one step above the base (`spec/xqvm/METERING.md`,
//! `quip-validator@0cc95c2`): `GETLINE` on a model 6 steps, `GETQUAD` 6,
//! and `VECGET` or `GETLINE` on a sample 2.

#![expect(
    unused_results,
    clippy::unwrap_used,
    reason = "test helpers - builder results and panics on failure are intentional"
)]

use xqvm::metering::{BASE_STEPS, MODEL_LOOKUP_STEPS, MODEL_QUAD_LOOKUP_STEPS, VEC_LOOKUP_STEPS};
use xqvm::{Error, Instruction as I, Program, RegVal, Register as R, Vm, codec};

fn op(c: &mut Vec<u8>, i: I) {
    c.extend(codec::encode(&i));
}

fn push(c: &mut Vec<u8>, v: i64) {
    op(
        c,
        I::Push8 {
            val: v.to_be_bytes(),
        },
    );
}

fn run(code: Vec<u8>, calldata: Vec<RegVal>) -> (Result<(), Error>, Vm) {
    let mut vm = Vm::new();
    vm.set_memory_limit(1 << 30)
        .set_step_limit(100_000_000)
        .set_output_slots(1)
        .set_calldata(calldata);
    let r = vm.run(&Program::new(code));
    (r, vm)
}

/// Steps charged by the single instruction `probe`, isolated by running the
/// same program with `filler` (base-step instructions of the same stack
/// effect) in its place.
fn probe_steps(setup: &[u8], probe: I, filler: &[I]) -> u64 {
    let mut a = setup.to_vec();
    op(&mut a, probe);
    op(&mut a, I::Halt {});
    let mut b = setup.to_vec();
    for f in filler {
        op(&mut b, *f);
    }
    op(&mut b, I::Halt {});
    let (ra, va) = run(a, vec![]);
    let (rb, vb) = run(b, vec![]);
    ra.unwrap();
    rb.unwrap();
    va.steps() + filler.len() as u64 * BASE_STEPS - vb.steps()
}

#[test]
fn m1_getline_on_a_model_costs_its_calibrated_lookup() {
    let mut setup = Vec::new();
    push(&mut setup, 1024);
    op(&mut setup, I::Bqmx { reg: R(0) });
    push(&mut setup, 7);
    let charged = probe_steps(&setup, I::GetLine { reg: R(0) }, &[I::Nop {}]);
    assert_eq!(charged, BASE_STEPS + MODEL_LOOKUP_STEPS);
    assert_eq!(charged, 6);
}

#[test]
fn m1_getquad_on_a_model_costs_its_calibrated_lookup() {
    let mut setup = Vec::new();
    push(&mut setup, 1024);
    op(&mut setup, I::Bqmx { reg: R(0) });
    push(&mut setup, 3);
    push(&mut setup, 9);
    // The filler keeps the same stack effect (pop 2, push 1) at 1 step: POP.
    let charged = probe_steps(&setup, I::GetQuad { reg: R(0) }, &[I::Pop {}]);
    assert_eq!(charged, BASE_STEPS + MODEL_QUAD_LOOKUP_STEPS);
    assert_eq!(charged, 6);
}

#[test]
fn m1_getline_on_a_sample_costs_a_vec_lookup() {
    let mut setup = Vec::new();
    push(&mut setup, 1024);
    op(&mut setup, I::Bsmx { reg: R(0) });
    push(&mut setup, 7);
    let charged = probe_steps(&setup, I::GetLine { reg: R(0) }, &[I::Nop {}]);
    assert_eq!(charged, BASE_STEPS + VEC_LOOKUP_STEPS);
    assert_eq!(charged, 2);
}

#[test]
fn m1_vecget_costs_a_vec_lookup() {
    let mut setup = Vec::new();
    op(&mut setup, I::VecI { reg: R(0) });
    push(&mut setup, 5);
    op(&mut setup, I::VecPush { reg: R(0) });
    push(&mut setup, 0);
    // The filler keeps the same stack effect (pop 1, push 1) at 1 step: NOP.
    let charged = probe_steps(&setup, I::VecGet { reg: R(0) }, &[I::Nop {}]);
    assert_eq!(charged, BASE_STEPS + VEC_LOOKUP_STEPS);
    assert_eq!(charged, 2);
}

/// One grid scan probed by [`a_grid_scan_of_a_model_pays_at_least_a_model_lookup`].
struct ScanCase {
    name: &'static str,
    /// A model register when true, a sample when false.
    model: bool,
    rows: i64,
    cols: i64,
    probe: I,
    operands: &'static [i64],
    expected: u64,
}

/// QUI-2543: a grid scan of a model pays at least `MODEL_LOOKUP_STEPS`, so a
/// one-cell scan costs what `GETLINE` costs for the same descent. Longer
/// scans, and every scan of a sample, keep `GRID_CELL_STEPS` per cell.
#[test]
fn a_grid_scan_of_a_model_pays_at_least_a_model_lookup() {
    use xqvm::metering::GRID_CELL_STEPS;
    let one_cell_model = BASE_STEPS + MODEL_LOOKUP_STEPS;
    let model_scan = |name, rows, cols, probe, operands, expected| ScanCase {
        name,
        model: true,
        rows,
        cols,
        probe,
        operands,
        expected,
    };
    let cases = [
        model_scan(
            "ROWSUM, one cell",
            4,
            1,
            I::RowSum { reg: R(0) },
            &[2],
            one_cell_model,
        ),
        model_scan(
            "COLSUM, one cell",
            1,
            4,
            I::ColSum { reg: R(0) },
            &[2],
            one_cell_model,
        ),
        model_scan(
            "ROWFIND, one cell",
            4,
            1,
            I::RowFind { reg: R(0) },
            &[2, 0],
            one_cell_model,
        ),
        model_scan(
            "COLFIND, one cell",
            1,
            4,
            I::ColFind { reg: R(0) },
            &[2, 0],
            one_cell_model,
        ),
        model_scan(
            "ROWSUM, two cells",
            2,
            2,
            I::RowSum { reg: R(0) },
            &[1],
            BASE_STEPS + 2 * GRID_CELL_STEPS,
        ),
        ScanCase {
            name: "ROWSUM of a sample, one cell",
            model: false,
            rows: 4,
            cols: 1,
            probe: I::RowSum { reg: R(0) },
            operands: &[2],
            expected: BASE_STEPS + GRID_CELL_STEPS,
        },
    ];
    for case in cases {
        // A 4-variable register gridded `rows x cols`, then the operands.
        let mut setup = Vec::new();
        push(&mut setup, 4);
        if case.model {
            op(&mut setup, I::Bqmx { reg: R(0) });
        } else {
            op(&mut setup, I::Bsmx { reg: R(0) });
        }
        push(&mut setup, case.rows);
        push(&mut setup, case.cols);
        op(&mut setup, I::Resize { reg: R(0) });
        for &v in case.operands {
            push(&mut setup, v);
        }
        // Every scan leaves one value where it popped its operands: a NOP
        // stands in for one operand, a POP for two.
        let filler = if case.operands.len() == 1 {
            I::Nop {}
        } else {
            I::Pop {}
        };
        let charged = probe_steps(&setup, case.probe, &[filler]);
        assert_eq!(charged, case.expected, "{}", case.name);
    }
    assert_eq!(one_cell_model, 6);
}

/// W3-008: an indexed write into a vec, or into a sample's assignment, costs
/// 3 steps.
#[test]
fn w3_008_indexed_writes_cost_a_vec_write() {
    use xqvm::metering::VEC_WRITE_STEPS;
    let mut vec_setup = Vec::new();
    op(&mut vec_setup, I::VecI { reg: R(0) });
    push(&mut vec_setup, 5);
    op(&mut vec_setup, I::VecPush { reg: R(0) });
    push(&mut vec_setup, 0);
    push(&mut vec_setup, 7);
    // The filler keeps the same stack effect (pop 2) at 1 step each: POP POP.
    let filler = [I::Pop {}, I::Pop {}];
    let vecset = probe_steps(&vec_setup, I::VecSet { reg: R(0) }, &filler);
    assert_eq!(vecset, BASE_STEPS + VEC_WRITE_STEPS);
    assert_eq!(vecset, 3);
    let mut sample_setup = Vec::new();
    push(&mut sample_setup, 1024);
    op(&mut sample_setup, I::Bsmx { reg: R(0) });
    push(&mut sample_setup, 7);
    push(&mut sample_setup, 1);
    for write in [I::SetLine { reg: R(0) }, I::AddLine { reg: R(0) }] {
        let charged = probe_steps(&sample_setup, write, &filler);
        assert_eq!(charged, BASE_STEPS + VEC_WRITE_STEPS, "{write:?}");
        assert_eq!(charged, 3);
    }
}

/// W3-008: each quadratic term of `ENERGY` costs 1 step, as a linear term.
#[test]
fn w3_008_energy_charges_a_quadratic_term_one_step() {
    use xqvm::metering::{MODEL_QUAD_TERM_STEPS, MODEL_TERM_STEPS, SAMPLE_COPY_STEPS};
    let energy = |linear: &[i64], quadratic: &[(i64, i64)]| {
        let mut c = Vec::new();
        push(&mut c, 8);
        op(&mut c, I::Bqmx { reg: R(0) });
        for &i in linear {
            push(&mut c, i);
            push(&mut c, 1);
            op(&mut c, I::SetLine { reg: R(0) });
        }
        for &(i, j) in quadratic {
            push(&mut c, i);
            push(&mut c, j);
            push(&mut c, 1);
            op(&mut c, I::SetQuad { reg: R(0) });
        }
        push(&mut c, 8);
        op(&mut c, I::Bsmx { reg: R(1) });
        // ENERGY pushes one value; the filler pushes one at 1 step: PUSH 0.
        probe_steps(
            &c,
            I::Energy {
                model: R(0),
                sample: R(1),
            },
            &[I::Push1 { val: [0] }],
        )
    };
    let base = energy(&[], &[]);
    assert_eq!(base, BASE_STEPS + 8 * SAMPLE_COPY_STEPS);
    assert_eq!(energy(&[1, 2], &[]) - base, 2 * MODEL_TERM_STEPS);
    assert_eq!(
        energy(&[], &[(0, 3), (1, 5)]) - base,
        2 * MODEL_QUAD_TERM_STEPS
    );
    assert_eq!(MODEL_QUAD_TERM_STEPS, 1);
}

/// QUI-2543: the lookup and indexed-write charges are keyed on the register's
/// kind. A register of any other kind pays `BASE_STEPS` alone for the
/// instruction and then raises the type fault, with no lookup or write
/// charge in between (`spec/xqvm/METERING.md`, the per-opcode cost table).
#[test]
fn a_wrong_kind_register_pays_only_the_base_step() {
    type Setup<'a> = &'a dyn Fn(&mut Vec<u8>) -> u64;
    use xqvm::metering::SAMPLE_COPY_STEPS;
    // Each setup fills r0 and returns the steps it charged.
    let int_reg = |c: &mut Vec<u8>| {
        push(c, 7);
        op(c, I::Stow { reg: R(0) });
        2 * BASE_STEPS
    };
    let sample_reg = |c: &mut Vec<u8>| {
        push(c, 4);
        op(c, I::Bsmx { reg: R(0) });
        2 * BASE_STEPS + 4 * SAMPLE_COPY_STEPS
    };
    let vec_reg = |c: &mut Vec<u8>| {
        op(c, I::VecI { reg: R(0) });
        BASE_STEPS
    };
    let cases: [(&str, Setup<'_>, &[i64], I); 6] = [
        (
            "GETLINE on an int",
            &int_reg,
            &[0],
            I::GetLine { reg: R(0) },
        ),
        (
            "GETQUAD on a sample",
            &sample_reg,
            &[0, 1],
            I::GetQuad { reg: R(0) },
        ),
        ("VECGET on an int", &int_reg, &[0], I::VecGet { reg: R(0) }),
        (
            "VECSET on an int",
            &int_reg,
            &[0, 1],
            I::VecSet { reg: R(0) },
        ),
        (
            "SETLINE on a vec",
            &vec_reg,
            &[0, 1],
            I::SetLine { reg: R(0) },
        ),
        (
            "ADDLINE on a vec",
            &vec_reg,
            &[0, 1],
            I::AddLine { reg: R(0) },
        ),
    ];
    for (name, setup, operands, probe) in cases {
        let mut c = Vec::new();
        let setup_steps = setup(&mut c);
        for &v in operands {
            push(&mut c, v);
        }
        op(&mut c, probe);
        op(&mut c, I::Halt {});
        let (r, vm) = run(c, vec![]);
        assert!(
            matches!(r, Err(Error::RegisterType { .. })),
            "{name}: {r:?}"
        );
        // The operands' pushes and the probe pay BASE_STEPS each, and
        // nothing more.
        let probe_steps = (operands.len() as u64 + 1) * BASE_STEPS;
        assert_eq!(vm.steps(), setup_steps + probe_steps, "{name}");
    }
}
