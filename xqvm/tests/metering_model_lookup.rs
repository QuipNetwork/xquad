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
//! headroom (`spec/xqvm/METERING.md`): `GETLINE` on a model 12 steps,
//! `GETQUAD` 20, and `VECGET` or `GETLINE` on a sample 9.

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
    assert_eq!(charged, 12);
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
    assert_eq!(charged, 20);
}

#[test]
fn m1_getline_on_a_sample_costs_a_vec_lookup() {
    let mut setup = Vec::new();
    push(&mut setup, 1024);
    op(&mut setup, I::Bsmx { reg: R(0) });
    push(&mut setup, 7);
    let charged = probe_steps(&setup, I::GetLine { reg: R(0) }, &[I::Nop {}]);
    assert_eq!(charged, BASE_STEPS + VEC_LOOKUP_STEPS);
    assert_eq!(charged, 9);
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
    assert_eq!(charged, 9);
}
