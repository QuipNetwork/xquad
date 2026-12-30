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

//! Integration tests for the XQVM bytecode interpreter.

#![expect(
    unused_results,
    clippy::expect_used,
    reason = "test helpers - builder results and panics on failure are intentional"
)]

use xqvm::bytecode::{InstructionBuilder, Register};
use xqvm::{
    DEFAULT_MEMORY_LIMIT, DEFAULT_STEP_LIMIT, Domain, Error, Instruction, RegVal, StackEffect, Vm,
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Build bytecode and run it on a fresh VM; return the VM.
fn run(build: impl FnOnce(&mut InstructionBuilder)) -> Vm {
    let mut b = InstructionBuilder::new();
    build(&mut b);
    let bytecode = b.build().expect("builder build");
    let mut vm = Vm::new();
    vm.run(&bytecode).expect("vm run");
    vm
}

/// Build bytecode and run it on a fresh VM; expect an error.
fn run_err(build: impl FnOnce(&mut InstructionBuilder)) -> Error {
    let mut b = InstructionBuilder::new();
    build(&mut b);
    let bytecode = b.build().expect("builder build");
    let mut vm = Vm::new();
    vm.run(&bytecode).expect_err("expected error")
}

// ---------------------------------------------------------------------------
// Arithmetic
// ---------------------------------------------------------------------------

#[test]
fn add_two_numbers() {
    let vm = run(|b| {
        b.emit_push(3).emit_push(4).emit_add().emit_halt();
    });
    assert_eq!(vm.stack(), &[7]);
}

#[test]
fn sub_two_numbers() {
    let vm = run(|b| {
        b.emit_push(10).emit_push(3).emit_sub().emit_halt();
    });
    assert_eq!(vm.stack(), &[7]);
}

#[test]
fn mul_two_numbers() {
    let vm = run(|b| {
        b.emit_push(6).emit_push(7).emit_mul().emit_halt();
    });
    assert_eq!(vm.stack(), &[42]);
}

#[test]
fn div_two_numbers() {
    let vm = run(|b| {
        b.emit_push(21).emit_push(3).emit_div().emit_halt();
    });
    assert_eq!(vm.stack(), &[7]);
}

#[test]
fn div_positive_operands_uses_floor() {
    let vm = run(|b| {
        b.emit_push(7).emit_push(2).emit_div().emit_halt();
    });
    assert_eq!(vm.stack(), &[3]);
}

#[test]
fn modulo_basic() {
    let vm = run(|b| {
        b.emit_push(17).emit_push(5).emit_modulo().emit_halt();
    });
    assert_eq!(vm.stack(), &[2]);
}

#[test]
fn neg_positive() {
    let vm = run(|b| {
        b.emit_push(42).emit_neg().emit_halt();
    });
    assert_eq!(vm.stack(), &[-42]);
}

#[test]
fn neg_negative() {
    let vm = run(|b| {
        b.emit_push(-7).emit_neg().emit_halt();
    });
    assert_eq!(vm.stack(), &[7]);
}

#[test]
fn add_past_i64_max_raises() {
    let err = run_err(|b| {
        b.emit_push(i64::MAX).emit_push(1).emit_add().emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// Comparison operators
// ---------------------------------------------------------------------------

#[test]
fn eq_equal() {
    let vm = run(|b| {
        b.emit_push(5).emit_push(5).emit_eq().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn eq_not_equal() {
    let vm = run(|b| {
        b.emit_push(5).emit_push(6).emit_eq().emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn lt_true() {
    let vm = run(|b| {
        b.emit_push(3).emit_push(5).emit_lt().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn lt_false() {
    let vm = run(|b| {
        b.emit_push(5).emit_push(3).emit_lt().emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn gt_true() {
    let vm = run(|b| {
        b.emit_push(5).emit_push(3).emit_gt().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn lte_equal() {
    let vm = run(|b| {
        b.emit_push(5).emit_push(5).emit_lte().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn gte_greater() {
    let vm = run(|b| {
        b.emit_push(6).emit_push(5).emit_gte().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

// ---------------------------------------------------------------------------
// Logical and bitwise operators
// ---------------------------------------------------------------------------

#[test]
fn not_zero() {
    let vm = run(|b| {
        b.emit_push(0).emit_not().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn not_nonzero() {
    let vm = run(|b| {
        b.emit_push(99).emit_not().emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn and_both_nonzero() {
    let vm = run(|b| {
        b.emit_push(1).emit_push(1).emit_and().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn and_one_zero() {
    let vm = run(|b| {
        b.emit_push(1).emit_push(0).emit_and().emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn or_one_nonzero() {
    let vm = run(|b| {
        b.emit_push(0).emit_push(1).emit_or().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn xor_different() {
    let vm = run(|b| {
        b.emit_push(1).emit_push(0).emit_xor().emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn xor_same() {
    let vm = run(|b| {
        b.emit_push(1).emit_push(1).emit_xor().emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn band_basic() {
    let vm = run(|b| {
        b.emit_push(0b1100)
            .emit_push(0b1010)
            .emit_b_and()
            .emit_halt();
    });
    assert_eq!(vm.stack(), &[0b1000]);
}

#[test]
fn bor_basic() {
    let vm = run(|b| {
        b.emit_push(0b1100)
            .emit_push(0b1010)
            .emit_b_or()
            .emit_halt();
    });
    assert_eq!(vm.stack(), &[0b1110]);
}

#[test]
fn bxor_basic() {
    let vm = run(|b| {
        b.emit_push(0b1100)
            .emit_push(0b1010)
            .emit_b_xor()
            .emit_halt();
    });
    assert_eq!(vm.stack(), &[0b0110]);
}

#[test]
fn bnot_basic() {
    let vm = run(|b| {
        b.emit_push(0i64).emit_b_not().emit_halt();
    });
    assert_eq!(vm.stack(), &[-1i64]);
}

#[test]
fn shl_basic() {
    let vm = run(|b| {
        b.emit_push(1).emit_push(4).emit_shl().emit_halt();
    });
    assert_eq!(vm.stack(), &[16]);
}

#[test]
fn shr_basic() {
    // Arithmetic right shift on a positive value matches integer division by 2^b.
    let vm = run(|b| {
        b.emit_push(16i64).emit_push(2).emit_shr().emit_halt();
    });
    assert_eq!(vm.stack(), &[4]);
}

#[test]
fn shr_preserves_sign_on_negative() {
    // `-1 >> 1` is `-1` under arithmetic shift: every bit is set, sign-extended.
    let vm = run(|b| {
        b.emit_push(-1i64).emit_push(1).emit_shr().emit_halt();
    });
    assert_eq!(vm.stack(), &[-1]);
}

#[test]
fn shr_arithmetic_negative_value() {
    // `-8 >> 1` == `-4`: the sign bit is replicated.
    let vm = run(|b| {
        b.emit_push(-8i64).emit_push(1).emit_shr().emit_halt();
    });
    assert_eq!(vm.stack(), &[-4]);
}

#[test]
fn shr_i64_min_does_not_overflow() {
    // Arithmetic SHR halves `i64::MIN` instead of producing `i64::MAX` (which
    // is what the old logical-shift implementation returned).
    let vm = run(|b| {
        b.emit_push(i64::MIN).emit_push(1).emit_shr().emit_halt();
    });
    assert_eq!(vm.stack(), &[i64::MIN / 2]);
}

// ---------------------------------------------------------------------------
// Stack operations
// ---------------------------------------------------------------------------

#[test]
fn push_pop() {
    let vm = run(|b| {
        b.emit_push(42).emit_pop().emit_halt();
    });
    assert_eq!(vm.stack(), []);
}

#[test]
fn copy_duplicates_top() {
    let vm = run(|b| {
        b.emit_push(7).emit_copy().emit_halt();
    });
    assert_eq!(vm.stack(), &[7, 7]);
}

#[test]
fn swap_swaps_top_two() {
    let vm = run(|b| {
        b.emit_push(1).emit_push(2).emit_swap().emit_halt();
    });
    assert_eq!(vm.stack(), &[2, 1]);
}

// ---------------------------------------------------------------------------
// Register load/store
// ---------------------------------------------------------------------------

#[test]
fn stow_and_load() {
    let vm = run(|b| {
        b.emit_push(99)
            .emit_stow(Register(0))
            .emit_load(Register(0))
            .emit_halt();
    });
    assert_eq!(vm.stack(), &[99]);
}

#[test]
fn load_on_never_written_register_faults() {
    let err = run_err(|b| {
        b.emit_load(Register(5)).emit_halt();
    });
    assert!(
        matches!(err, Error::UnsetRegister { reg: 5, .. }),
        "expected UnsetRegister for reg 5, got {err:?}",
    );
}

// ---------------------------------------------------------------------------
// Unconditional and conditional jumps
// ---------------------------------------------------------------------------

#[test]
fn unconditional_jump_skips_code() {
    // PUSH 1 / JUMP over PUSH 99 / PUSH 2 / HALT
    let mut b = InstructionBuilder::new();
    let skip = b.label();
    b.emit_push(1)
        .emit_jump(skip)
        .emit_push(99)
        .place(skip)
        .unwrap()
        .emit_push(2)
        .emit_halt();
    let bytecode = b.build().unwrap();
    let mut vm = Vm::new();
    vm.run(&bytecode).unwrap();
    // stack should be [1, 2] -- 99 was skipped
    assert_eq!(vm.stack(), &[1, 2]);
}

#[test]
fn conditional_jump_taken() {
    let mut b = InstructionBuilder::new();
    let done = b.label();
    b.emit_push(1)
        .emit_jump_if(done)
        .emit_push(99)
        .place(done)
        .unwrap()
        .emit_push(2)
        .emit_halt();
    let bytecode = b.build().unwrap();
    let mut vm = Vm::new();
    vm.run(&bytecode).unwrap();
    assert_eq!(vm.stack(), &[2]);
}

#[test]
fn conditional_jump_not_taken() {
    let mut b = InstructionBuilder::new();
    let done = b.label();
    b.emit_push(0)
        .emit_jump_if(done)
        .emit_push(99)
        .place(done)
        .unwrap()
        .emit_push(2)
        .emit_halt();
    let bytecode = b.build().unwrap();
    let mut vm = Vm::new();
    vm.run(&bytecode).unwrap();
    assert_eq!(vm.stack(), &[99, 2]);
}

// ---------------------------------------------------------------------------
// RANGE loop counting from 0 to N, accumulating a sum
// ---------------------------------------------------------------------------

#[test]
fn range_loop_sum_0_to_5() {
    // RANGE loop: sum = 0+1+2+3+4 = 10 (range [0, 5)).
    // The loop body executes once per value in [0, 5).
    let mut b = InstructionBuilder::new();

    b.emit_push(0).emit_stow(Register(0)); // r0 = 0 (accumulator)
    b.emit_push(0).emit_push(5).emit_range(); // RANGE [0, 5)
    b.emit_l_val(Register(1)); // r1 = current loop value
    b.emit_load(Register(1))
        .emit_load(Register(0))
        .emit_add()
        .emit_stow(Register(0)); // r0 += r1
    b.emit_next();
    b.emit_load(Register(0)).emit_halt();

    let bytecode = b.build().unwrap();
    let mut vm = Vm::new();
    vm.run(&bytecode).unwrap();
    assert_eq!(vm.stack(), &[10]);
}

#[test]
fn range_loop_zero_count_skips_body() {
    // RANGE with count=0: body is skipped entirely (no do-while).
    // The VM scans forward to the matching NEXT without pushing a loop frame.
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_push(0).emit_range();
    b.emit_push(99); // body: never runs
    b.emit_next();
    b.emit_halt();
    let bytecode = b.build().unwrap();
    let mut vm = Vm::new();
    vm.run(&bytecode).unwrap();
    assert_eq!(vm.stack(), &[]);
}

#[test]
fn range_checks_its_exclusive_bound() {
    // `end = start + count` was a `wrapping_add`, so this program ran one
    // iteration where exact integer arithmetic runs three, with different
    // register contents and different step counts -- and step count is metering on a chain
    // that prices per step. `SPEC.md` ranges its overflow rule over every
    // i64 operation the VM performs on a program's behalf; loop control is
    // not carved out of it.
    let err = run_err(|b| {
        b.emit_push(i64::MAX - 1).emit_push(3).emit_range();
        b.emit_lidx(Register(0));
        b.emit_next().emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn range_at_the_exact_upper_bound_still_runs() {
    // The boundary the check must not move: `start + count == i64::MAX` is
    // representable, so the loop runs its one iteration and `current`
    // reaches `i64::MAX - 1`.
    let vm = run(|b| {
        b.emit_push(i64::MAX - 1).emit_push(1).emit_range();
        b.emit_lidx(Register(0)).emit_load(Register(0));
        b.emit_next().emit_halt();
    });
    assert_eq!(vm.stack(), &[i64::MAX - 1]);
}

#[test]
fn next_cannot_advance_a_range_past_the_representable_range() {
    // `NEXT`'s counter advance was a bare `*current += 1`, which panicked
    // under a profile with overflow checks and wrapped without them. It is
    // checked now. With `RANGE`'s bound checked, `current + 1 <= end <=
    // i64::MAX` holds for every frame the VM can build, so the shortest
    // program that used to reach the panic is rejected one instruction
    // earlier -- which is what this asserts.
    let err = run_err(|b| {
        b.emit_push(i64::MAX).emit_push(1).emit_range();
        b.emit_next().emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn slack_checks_its_index_arithmetic() {
    // `vec.push(start_index + i)` was bare. `start_index` comes straight off
    // the value stack, so the second iteration leaves the range: the program
    // charges 64 bytes and passes at any default budget, then panics under
    // `ci-test` and wraps under `release`. No vector was anywhere near the
    // boundary.
    let err = run_err(|b| {
        b.emit_vec_i(Register(0));
        b.emit_vec_i(Register(1));
        b.emit_push(i64::MAX).emit_push(3);
        b.emit(Instruction::Slack {
            indices: Register(0),
            coeffs: Register(1),
        });
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn slack_at_the_exact_upper_bound_still_appends() {
    // The boundary: `capacity = 1` appends exactly one entry, so
    // `start_index + 0 == i64::MAX` is the largest index SLACK can write and
    // must not be rejected.
    let vm = run(|b| {
        b.emit_vec_i(Register(0));
        b.emit_vec_i(Register(1));
        b.emit_push(i64::MAX).emit_push(1);
        b.emit(Instruction::Slack {
            indices: Register(0),
            coeffs: Register(1),
        });
        b.emit_halt();
    });
    assert_eq!(*vm.register(0), RegVal::VecInt(vec![i64::MAX]));
    assert_eq!(*vm.register(1), RegVal::VecInt(vec![1]));
}

#[test]
fn slack_rejecting_coeffs_leaves_indices_unmutated() {
    // `coeffs` used to be discriminated only after the index loop had
    // already appended to `indices`, so a `SLACK` that faults grew a
    // register on its way out. Both registers are resolved before either is
    // written now.
    //
    // The conformance vector of the same name pins the fault identity; only
    // a crate-local test can read the register afterwards, which is the half
    // that discriminates the ordering.
    let mut b = InstructionBuilder::new();
    b.emit_vec_i(Register(0));
    b.emit_push(7).emit_stow(Register(1));
    b.emit_push(0).emit_push(3);
    b.emit(Instruction::Slack {
        indices: Register(0),
        coeffs: Register(1),
    });
    b.emit_halt();
    let bytecode = b.build().expect("builder build");
    let mut vm = Vm::new();
    let err = vm.run(&bytecode).expect_err("expected error");
    assert!(
        matches!(err, Error::RegisterType { reg: 1, .. }),
        "expected RegisterType on r1, got {err:?}"
    );
    assert_eq!(
        *vm.register(0),
        RegVal::VecInt(vec![]),
        "a faulting SLACK must not have appended to its indices register"
    );
}

// ---------------------------------------------------------------------------
// ITER loop over a vec
// ---------------------------------------------------------------------------

#[test]
fn iter_loop_over_vec_int() {
    // Build [10, 20, 30] in r0, then ITER over the full slice [0, 3) and sum
    // elements into r1.
    let mut b = InstructionBuilder::new();

    b.emit_vec_i(Register(0)); // r0 = []
    b.emit_push(10).emit_vec_push(Register(0));
    b.emit_push(20).emit_vec_push(Register(0));
    b.emit_push(30).emit_vec_push(Register(0));

    b.emit_push(0).emit_stow(Register(1)); // r1 = 0 (accumulator)
    b.emit_push(0).emit_push(3).emit_iter(Register(0)); // ITER r0 over [0, 3)
    b.emit_l_val(Register(2)); // r2 = current element
    b.emit_load(Register(2))
        .emit_load(Register(1))
        .emit_add()
        .emit_stow(Register(1));
    b.emit_next();
    b.emit_load(Register(1)).emit_halt();

    let bytecode = b.build().unwrap();
    let mut vm = Vm::new();
    vm.run(&bytecode).unwrap();
    assert_eq!(vm.stack(), &[60]);
}

#[test]
fn iter_loop_over_slice_skips_outside_range() {
    // Iterate vec[1..3] of [10, 20, 30, 40, 50], summing 20 + 30 + 40 = 90.
    let vm = run(|b| {
        b.emit_vec_i(Register(0));
        for v in [10, 20, 30, 40, 50] {
            b.emit_push(v).emit_vec_push(Register(0));
        }
        b.emit_push(0).emit_stow(Register(1));
        b.emit_push(1).emit_push(4).emit_iter(Register(0));
        b.emit_l_val(Register(2));
        b.emit_load(Register(2))
            .emit_load(Register(1))
            .emit_add()
            .emit_stow(Register(1));
        b.emit_next();
        b.emit_load(Register(1)).emit_halt();
    });
    assert_eq!(vm.stack(), &[20 + 30 + 40]);
}

#[test]
fn iter_lval_uses_slice_copy_not_source_vec() {
    // ITER copies the slice, so mutating the source vec inside the body
    // must not be visible to subsequent LVAL calls. Set vec[0] = 999 in
    // the first iteration and check that the second iteration still sees
    // the original 20.
    let vm = run(|b| {
        b.emit_vec_i(Register(0));
        b.emit_push(10).emit_vec_push(Register(0));
        b.emit_push(20).emit_vec_push(Register(0));
        b.emit_push(0).emit_push(2).emit_iter(Register(0));
        b.emit_l_val(Register(1));
        b.emit_load(Register(1));
        // Overwrite vec[0] to 999 mid-loop.
        b.emit_push(0).emit_push(999).emit_vec_set(Register(0));
        b.emit_next();
        b.emit_halt();
    });
    // First iteration should yield 10, second should yield 20 (not 999),
    // so the stack ends up as [10, 20].
    assert_eq!(vm.stack(), &[10, 20]);
}

#[test]
fn iter_rejects_negative_start() {
    let err = run_err(|b| {
        b.emit_vec_i(Register(0));
        b.emit_push(1).emit_vec_push(Register(0));
        b.emit_push(-1).emit_push(1).emit_iter(Register(0));
        b.emit_next().emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { index: -1, .. }),
        "expected IndexOutOfBounds with index=-1, got {err:?}"
    );
}

#[test]
fn iter_rejects_end_past_len() {
    let err = run_err(|b| {
        b.emit_vec_i(Register(0));
        b.emit_push(1).emit_vec_push(Register(0));
        b.emit_push(0).emit_push(5).emit_iter(Register(0));
        b.emit_next().emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { index: 5, .. }),
        "expected IndexOutOfBounds with index=5, got {err:?}"
    );
}

#[test]
fn iter_skips_an_inverted_range() {
    // The empty-loop-skip clause in spec/xqvm/ISA.md is stated as
    // `start_idx >= end_idx`, so an inverted range is empty rather than
    // erroneous: the body is skipped and execution resumes after NEXT.
    let vm = run(|b| {
        b.emit_vec_i(Register(0));
        b.emit_push(1).emit_vec_push(Register(0));
        b.emit_push(2).emit_vec_push(Register(0));
        b.emit_push(0).emit_stow(Register(1));
        b.emit_push(2).emit_push(1).emit_iter(Register(0));
        b.emit_load(Register(1)).emit_inc().emit_stow(Register(1));
        b.emit_next().emit_halt();
    });
    assert_eq!(*vm.register(1), RegVal::Int(0), "body must not run");
}

#[test]
fn iter_resolves_its_register_before_it_skips() {
    // `ITER` carries a `read` effect on its register that the checker's
    // static type system depends on, so an empty slice does not excuse the
    // VM from resolving the register: an `ITER` whose register does not hold
    // a vec raises whether or not the body would have run. Returning
    // `SkipLoop` first made a stored program that aborted with a
    // register-type fault on 0.3.x complete and write outputs.
    let err = run_err(|b| {
        b.emit_push(7).emit_stow(Register(0));
        b.emit_push(1).emit_push(1).emit_iter(Register(0));
        b.emit_next().emit_halt();
    });
    assert!(
        matches!(err, Error::RegisterType { reg: 0, .. }),
        "expected RegisterType, got {err:?}"
    );
}

#[test]
fn iter_over_an_unset_register_raises_even_when_the_slice_is_empty() {
    // The same ordering rule for the other non-vec kind reachable here.
    // `Unset` is what a register holds before anything writes it, so this is
    // the shortest program in the class.
    //
    // The identity is `UnsetRegister`, not `RegisterType`: SPEC.md's Faults
    // table names them as distinct faults -- `UnsetRegister` for a register
    // never written, `TypeMismatch` for the wrong kind -- so folding "never
    // written" into the type arm reported the wrong one. Also pinned by the
    // `iter_unset_register` vector.
    let err = run_err(|b| {
        b.emit_push(0).emit_push(0).emit_iter(Register(3));
        b.emit_next().emit_halt();
    });
    assert!(
        matches!(err, Error::UnsetRegister { reg: 3, .. }),
        "expected UnsetRegister, got {err:?}"
    );
}

#[test]
fn lidx_in_range_loop_returns_current_value() {
    // Iterate 5..8 and capture LIDX into r0 each step. The first iteration
    // is observable on the stack via LOAD r0 before NEXT runs.
    let vm = run(|b| {
        b.emit_push(5).emit_push(3).emit_range();
        b.emit_lidx(Register(0));
        b.emit_load(Register(0));
        b.emit_next();
        b.emit_halt();
    });
    // Stack accumulates the LIDX values for each iteration in order.
    assert_eq!(vm.stack(), &[5, 6, 7]);
}

#[test]
fn lidx_matches_lval_in_range_loop() {
    // For RANGE loops the spec says LIDX is equivalent to LVAL because the
    // loop values are themselves indices. Verify by capturing both and
    // comparing.
    let vm = run(|b| {
        b.emit_push(10).emit_push(3).emit_range();
        b.emit_lidx(Register(0));
        b.emit_l_val(Register(1));
        b.emit_load(Register(0));
        b.emit_load(Register(1));
        b.emit_next();
        b.emit_halt();
    });
    // Each iteration pushes [LIDX, LVAL]; the identity holds for every
    // iteration in [10, 11, 12].
    assert_eq!(vm.stack(), &[10, 10, 11, 11, 12, 12]);
}

#[test]
fn lidx_in_iter_loop_returns_position() {
    // For ITER loops LIDX returns the current position within the *source*
    // vec, i.e. start_offset + index. Iterate the full vec so positions
    // start at 0.
    let vm = run(|b| {
        b.emit_vec_i(Register(0));
        b.emit_push(100).emit_vec_push(Register(0));
        b.emit_push(200).emit_vec_push(Register(0));
        b.emit_push(300).emit_vec_push(Register(0));
        b.emit_push(0).emit_push(3).emit_iter(Register(0));
        b.emit_lidx(Register(1));
        b.emit_load(Register(1));
        b.emit_next();
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[0, 1, 2]);
}

#[test]
fn lidx_in_iter_slice_reports_absolute_position() {
    // Iterating vec[2..5] should give LIDX values 2, 3, 4 -- the original
    // vec positions, not 0, 1, 2.
    let vm = run(|b| {
        b.emit_vec_i(Register(0));
        for v in [10, 20, 30, 40, 50] {
            b.emit_push(v).emit_vec_push(Register(0));
        }
        b.emit_push(2).emit_push(5).emit_iter(Register(0));
        b.emit_lidx(Register(1));
        b.emit_load(Register(1));
        b.emit_next();
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[2, 3, 4]);
}

#[test]
fn lidx_outside_loop_errors() {
    // No active loop -> LIDX must surface NoActiveLoop, mirroring how
    // LVAL/NEXT behave.
    let err = run_err(|b| {
        b.emit_lidx(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::NoActiveLoop { .. }),
        "expected NoActiveLoop, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// VEC/VECI operations
// ---------------------------------------------------------------------------

#[test]
fn vec_push_get_set_len() {
    // Stack order for VECSET: pop value first, then index.
    // So to set vec[0]=999, push idx=0 first, then val=999.
    let vm = run(|b| {
        b.emit_vec_i(Register(0));
        b.emit_push(100).emit_vec_push(Register(0));
        b.emit_push(200).emit_vec_push(Register(0));
        b.emit_push(300).emit_vec_push(Register(0));
        // len should be 3
        b.emit_vec_len(Register(0));
        // get index 1 -> 200
        b.emit_push(1).emit_vec_get(Register(0));
        // set index 0 to 999: push idx first, val second
        b.emit_push(0).emit_push(999).emit_vec_set(Register(0));
        // get index 0 -> 999
        b.emit_push(0).emit_vec_get(Register(0));
        b.emit_halt();
    });
    // stack should be [3, 200, 999]
    assert_eq!(vm.stack(), &[3, 200, 999]);
}

// ---------------------------------------------------------------------------
// XQMX model allocation (BQMX), setline, getline, setquad, getquad
//
// Stack convention for model instructions (pops from top):
//   SETLINE:  pop val (top), pop i  -> set linear[i] = val
//   ADDLINE:  pop delta (top), pop i -> add delta to linear[i]
//   GETLINE:  pop i -> push linear[i]
//   SETQUAD:  pop val (top), pop j, pop i -> set quad[i,j] = val
//   ADDQUAD:  pop delta (top), pop j, pop i -> add delta to quad[i,j]
//   GETQUAD:  pop j (top), pop i -> push quad[i,j]
// ---------------------------------------------------------------------------

#[test]
fn bqmx_setline_getline() {
    // To set linear[2]=7: push i=2 first, then val=7 on top.
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0)); // r0 = QUBO(4)
        // setline: i=2, val=7 -- push i first, val on top
        b.emit_push(2).emit_push(7).emit_set_line(Register(0));
        // getline: i=2 -> 7
        b.emit_push(2).emit_get_line(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[7]);
}

#[test]
fn bqmx_addline() {
    // set linear[0]=5, then add 3: linear[0] should be 8.
    // SETLINE: push i=0, push val=5. ADDLINE: push i=0, push delta=3.
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(0).emit_push(5).emit_set_line(Register(0));
        b.emit_push(0).emit_push(3).emit_add_line(Register(0));
        b.emit_push(0).emit_get_line(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[8]);
}

#[test]
fn bqmx_setquad_getquad() {
    // To set quad[1,2]=-1: push i=1, j=2, val=-1 (val on top).
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        // setquad: i=1, j=2, val=-1 -- push i, j, val
        b.emit_push(1)
            .emit_push(2)
            .emit_push(-1)
            .emit_set_quad(Register(0));
        // getquad: pop j=2 (top), pop i=1 -> push quad[1,2]=-1
        b.emit_push(2).emit_push(1).emit_get_quad(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[-1]);
}

#[test]
fn bqmx_addquad() {
    // set quad[0,1]=3, add 2: quad[0,1] should be 5.
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(0)
            .emit_push(1)
            .emit_push(3)
            .emit_set_quad(Register(0));
        b.emit_push(0)
            .emit_push(1)
            .emit_push(2)
            .emit_add_quad(Register(0));
        b.emit_push(1).emit_push(0).emit_get_quad(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[5]);
}

#[test]
fn getline_absent_returns_zero() {
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(3).emit_get_line(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

// --- Index bounds -----------------------------------------------------------
//
// The linear trio has always bounded its index against the register's
// declared size; the quadratic trio and the two pairwise constraints only
// rejected negatives, so any non-negative i64 was accepted and the write
// landed in the sparse map. The spec bounds all of them, so every program
// below used to halt clean where it must raise.
//
// Read and write are bounded alike: `GETQUAD` returning 0 for an index the
// matching `SETQUAD` refuses would leave one family disagreeing with itself
// about which variables exist.
//
// Every pair below is asymmetric, and each test puts the out-of-range operand
// on a different side, so a check written against the wrong operand fails
// rather than passing by symmetry.

#[test]
fn get_line_index_past_size_raises() {
    // The declared size is the bound, not the extent of the sparse map:
    // `getline_absent_returns_zero` reads index 3 of the same model and gets
    // 0, so this pins the size and not merely the absence of an entry.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(4).emit_get_line(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 4,
                len: 4,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn get_quad_index_past_size_raises() {
    // Push order is i then j, so the out-of-range operand here is j.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(1).emit_push(9).emit_get_quad(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 9,
                len: 4,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn set_quad_index_past_size_raises() {
    // Push order is i, j, val. The write used to land: a size-4 model came
    // out holding quad[1, 9], and a later ENERGY against a size-4 sample
    // then failed with SizeMismatch far from the instruction at fault.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(1)
            .emit_push(9)
            .emit_push(7)
            .emit_set_quad(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 9,
                len: 4,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn add_quad_index_past_size_raises() {
    // i out of range and j inside it, the mirror of the SETQUAD case above.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(9)
            .emit_push(1)
            .emit_push(7)
            .emit_add_quad(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 9,
                len: 4,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn set_quad_reports_i_before_j() {
    // Both operands are out of range, so this pins which one the diagnostic
    // names. The check runs before the i > j normalisation, so the reported
    // index is the operand the program supplied rather than whichever one
    // sorted lower.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(11)
            .emit_push(9)
            .emit_push(7)
            .emit_set_quad(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { index: 11, .. }),
        "expected IndexOutOfBounds with index=11, got {err:?}"
    );
}

#[test]
fn set_quad_negative_index_raises() {
    // The negative half of the same bound. It was already rejected, by the
    // usize conversion rather than the comparison, and both halves must
    // report the same identity and the same raw operand.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(1)
            .emit_push(-1)
            .emit_push(7)
            .emit_set_quad(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: -1,
                len: 4,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn exclude_index_past_size_raises() {
    // Push order is i, j, penalty. EXCLUDE writes one quadratic coefficient
    // and inherited the same missing bound: the constraint was attached to a
    // variable outside the model, so it constrained nothing and the model
    // still solved cleanly.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(2)
            .emit_push(100)
            .emit_push(1)
            .emit_exclude(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 100,
                len: 4,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn implies_index_past_size_raises() {
    // IMPLIES writes a linear term at i and a quadratic one at (i, j), so it
    // is the case where an unbounded index reaches both surfaces. i is the
    // out-of-range operand here, the one the linear write uses.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(100)
            .emit_push(2)
            .emit_push(1)
            .emit_implies(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 100,
                len: 4,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// ENERGY computation
// ---------------------------------------------------------------------------

#[test]
fn energy_simple_qubo_all_zero_sample() {
    // Model: H(x) = -x0 + 2*x0*x1
    // Sample: [0, 0] (BSMX default) -> H = 0
    let vm = run(|b| {
        b.emit_push(2).emit_bqmx(Register(0));
        // set linear[0] = -1: push i=0, val=-1
        b.emit_push(0).emit_push(-1).emit_set_line(Register(0));
        // set quad[0,1] = 2: push i=0, j=1, val=2
        b.emit_push(0)
            .emit_push(1)
            .emit_push(2)
            .emit_set_quad(Register(0));
        // BSMX creates sample initialized to [0, 0]
        b.emit_push(2).emit_bsmx(Register(1));
        b.emit_energy(Register(0), Register(1));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn energy_spin_ising_all_minus_one() {
    // Model: H(s) = s0*s1, sample = [-1, -1] -> H = (-1)*(-1) = 1
    let vm = run(|b| {
        b.emit_push(2).emit_sqmx(Register(0));
        // set quad[0,1] = 1: push i=0, j=1, val=1
        b.emit_push(0)
            .emit_push(1)
            .emit_push(1)
            .emit_set_quad(Register(0));
        // SSMX creates sample initialized to [-1, -1]
        b.emit_push(2).emit_ssmx(Register(1));
        b.emit_energy(Register(0), Register(1));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[1]);
}

#[test]
fn energy_rejects_model_in_sample_slot() {
    // Both slots hold a Model; ENERGY must reject because `spec/xqvm/ISA.md`
    // (`ENERGY`) requires a Sample in the second register. The shortcut that
    // allowed Model-as-sample was removed in QUI-410.
    let err = run_err(|b| {
        b.emit_push(2).emit_bqmx(Register(0));
        b.emit_push(2).emit_bqmx(Register(1));
        b.emit_energy(Register(0), Register(1));
        b.emit_halt();
    });
    match err {
        Error::RegisterType {
            reg: 1,
            expected: "sample",
            got: "model",
        } => {}
        other => panic!(
            "expected RegisterType {{ expected: \"sample\", got: \"model\" }}, got {other:?}"
        ),
    }
}

#[test]
fn energy_rejects_int_in_sample_slot() {
    // Non-XQMX values in the sample slot still produce a clear RegisterType
    // error.
    let err = run_err(|b| {
        b.emit_push(2).emit_bqmx(Register(0));
        b.emit_push(0).emit_stow(Register(1));
        b.emit_energy(Register(0), Register(1));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::RegisterType {
                reg: 1,
                expected: "sample",
                ..
            }
        ),
        "expected RegisterType expected=sample, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// INPUT/OUTPUT
// ---------------------------------------------------------------------------

#[test]
fn input_output_roundtrip() {
    let mut b = InstructionBuilder::new();
    // Input slot 0 into r0, output r0 to slot 0.
    b.emit_push(0).emit_input(Register(0));
    b.emit_push(0).emit_output(Register(0));
    b.emit_halt();
    let bytecode = b.build().unwrap();

    let mut vm = Vm::new();
    vm.set_calldata(vec![RegVal::Int(42)]).set_output_slots(4);
    vm.run(&bytecode).unwrap();
    assert_eq!(vm.outputs()[0], RegVal::Int(42));
}

// ---------------------------------------------------------------------------
// IDXGRID and IDXTRIU
// ---------------------------------------------------------------------------

#[test]
fn idx_grid_basic() {
    // IDXGRID pops cols, col, row: row=1, col=2, cols=4 -> 1*4+2 = 6
    // Push row first (bottom), then col, then cols (top)
    let vm = run(|b| {
        b.emit_push(1)
            .emit_push(2)
            .emit_push(4)
            .emit_idx_grid()
            .emit_halt();
    });
    assert_eq!(vm.stack(), &[6]);
}

#[test]
fn idx_triu_basic() {
    // IDXTRIU pops j (top), then i: i=1, j=3 -> 3*2/2 + 1 = 4
    // Push i first, j second (j on top)
    let vm = run(|b| {
        b.emit_push(1).emit_push(3).emit_idx_triu().emit_halt();
    });
    assert_eq!(vm.stack(), &[4]);
}

#[test]
fn idx_grid_checks_its_intermediate_product() {
    // row * cols leaves the range while row * cols + col lands back inside
    // it: 2^62 * 2 = 2^63 is not representable, but 2^63 - 1 is. A VM that
    // computes in a wider type and range-checks only the pushed result
    // accepts this program and pushes i64::MAX. Rust chains `checked_*`, so
    // it raises -- and per `spec/xqvm/SPEC.md` every i64 operation the VM
    // performs on a program's behalf is checked, intermediates included.
    let err = run_err(|b| {
        b.emit_push(1_i64 << 62)
            .emit_push(-1)
            .emit_push(2)
            .emit_idx_grid()
            .emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn idx_triu_checks_its_intermediate_product() {
    // The mirror: j * (j - 1) = 2^64 - 2^32 leaves the range, while the
    // halved result 2^63 - 2^31 is representable.
    let err = run_err(|b| {
        b.emit_push(0)
            .emit_push(1_i64 << 32)
            .emit_idx_triu()
            .emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn idx_triu_does_not_require_ordered_operands() {
    // The mnemonic's doc string claimed `(i <= j)` as a caller precondition
    // long after the handler started swapping the pair itself, in the opcode
    // table, in `opcodes.yaml` and on two generated pages that ship with the
    // crate. Neither ordering is a precondition, and negative operands are
    // admissible: the consuming opcode bounds-checks the index.
    let ordered = run(|b| {
        b.emit_push(1).emit_push(3).emit_idx_triu().emit_halt();
    });
    let swapped = run(|b| {
        b.emit_push(3).emit_push(1).emit_idx_triu().emit_halt();
    });
    assert_eq!(ordered.stack(), &[4]);
    assert_eq!(swapped.stack(), ordered.stack());
}

// ---------------------------------------------------------------------------
// Error cases
// ---------------------------------------------------------------------------

#[test]
fn stack_underflow_on_pop() {
    let err = run_err(|b| {
        b.emit_pop().emit_halt();
    });
    assert!(matches!(err, Error::StackUnderflow { .. }));
}

#[test]
fn stack_underflow_on_add() {
    let err = run_err(|b| {
        b.emit_push(1).emit_add().emit_halt();
    });
    assert!(matches!(err, Error::StackUnderflow { .. }));
}

#[test]
fn division_by_zero() {
    let err = run_err(|b| {
        b.emit_push(5).emit_push(0).emit_div().emit_halt();
    });
    assert!(matches!(err, Error::DivisionByZero { .. }));
}

#[test]
fn modulo_by_zero() {
    let err = run_err(|b| {
        b.emit_push(5).emit_push(0).emit_modulo().emit_halt();
    });
    assert!(matches!(err, Error::DivisionByZero { .. }));
}

#[test]
fn step_limit_exceeded() {
    // Infinite loop: PUSH 1 / JUMPI back to start.
    let mut b = InstructionBuilder::new();
    let top = b.label();
    b.place(top)
        .unwrap()
        .emit_push(1)
        .emit_jump_if(top)
        .emit_halt();
    let bytecode = b.build().unwrap();

    let mut vm = Vm::new();
    vm.set_step_limit(100);
    let err = vm.run(&bytecode).expect_err("expected step limit error");
    assert!(matches!(err, Error::StepLimitExceeded { .. }));
}

#[test]
fn zero_step_limit_executes_nothing() {
    // The limit is exact. `0` used to mean `u64::MAX`, which made the safest
    // looking value the most dangerous one -- an embedder taking a step limit
    // from untrusted input would run unbounded. See QUI-1053.
    //
    // The program is two instructions rather than the `NOP`/`JUMP` loop this
    // test used to drive: against the regression it exists to catch, that
    // loop does not terminate, so the test ran to the CI job timeout instead
    // of failing. `PUSH 1 / HALT` proves the same property -- a zero budget
    // executes nothing -- and fails in milliseconds.
    let mut b = InstructionBuilder::new();
    b.emit_push(1).emit_halt();
    let bytecode = b.build().unwrap();

    let mut vm = Vm::new();
    vm.set_step_limit(0);
    let err = vm
        .run(&bytecode)
        .expect_err("a zero step limit must execute nothing");
    assert!(matches!(err, Error::StepLimitExceeded { .. }));
    assert_eq!(vm.steps(), 0, "no instruction may have run");
    assert!(vm.stack().is_empty(), "the PUSH may not have run");
}

#[test]
fn unlimited_steps_runs_to_completion() {
    // Opting out of the bound is still possible, but it has to be said aloud.
    let mut b = InstructionBuilder::new();
    for _ in 0..100 {
        b.emit_nop();
    }
    b.emit_halt();
    let bytecode = b.build().unwrap();

    let mut bounded = Vm::new();
    bounded.set_step_limit(10);
    assert!(matches!(
        bounded.run(&bytecode).expect_err("10 steps is not enough"),
        Error::StepLimitExceeded { .. }
    ));

    let mut unbounded = Vm::new();
    unbounded.set_unlimited_steps();
    unbounded
        .run(&bytecode)
        .expect("runs to HALT with no bound");
    assert_eq!(unbounded.steps(), 101);
}

#[test]
fn step_limit_equal_to_instruction_count_succeeds() {
    // Three instructions and no HALT: the program ends by running off the
    // end of the stream after executing exactly three instructions. The
    // limit bounds instructions executed, so the end-of-stream probe is
    // neither charged nor counted.
    let mut b = InstructionBuilder::new();
    b.emit_push(1).emit_push(2).emit_add();
    let bytecode = b.build().unwrap();

    let mut vm = Vm::new();
    vm.set_step_limit(3);
    vm.run(&bytecode)
        .expect("a budget of exactly the instruction count must suffice");
    assert_eq!(vm.steps(), 3, "the end-of-stream probe must not count");
    assert_eq!(vm.stack(), &[3]);
}

#[test]
fn step_limit_one_below_instruction_count_fails() {
    let mut b = InstructionBuilder::new();
    b.emit_push(1).emit_push(2).emit_add();
    let bytecode = b.build().unwrap();

    let mut vm = Vm::new();
    vm.set_step_limit(2);
    let err = vm.run(&bytecode).expect_err("two steps is one too few");
    assert!(matches!(err, Error::StepLimitExceeded { .. }));
    assert_eq!(vm.steps(), 2, "both budgeted instructions ran");
}

#[test]
fn invalid_shift_negative() {
    let err = run_err(|b| {
        b.emit_push(1).emit_push(-1).emit_shl().emit_halt();
    });
    assert!(matches!(err, Error::InvalidShift { .. }));
}

#[test]
fn invalid_shift_too_large() {
    let err = run_err(|b| {
        b.emit_push(1).emit_push(64).emit_shl().emit_halt();
    });
    assert!(matches!(err, Error::InvalidShift { .. }));
}

#[test]
fn invalid_shift_covers_shr_as_well_as_shl() {
    // SHR had no fault coverage, and it is the starker half of what this
    // pins: `8 >> 64` on unbounded integers is 0, well inside the i64
    // range, so no range check would ever see it; only the shift-amount
    // check raises. No overflow is involved, so the arithmetic sweep could
    // not have found it.
    let negative = run_err(|b| {
        b.emit_push(8).emit_push(-1).emit_shr().emit_halt();
    });
    assert!(matches!(negative, Error::InvalidShift { amount: -1, .. }));
    let too_large = run_err(|b| {
        b.emit_push(8).emit_push(64).emit_shr().emit_halt();
    });
    assert!(matches!(too_large, Error::InvalidShift { amount: 64, .. }));
}

#[test]
fn energy_overflow_reports_the_instruction_that_failed() {
    // Every neighbouring model call attaches the program counter with
    // `at_pos`; ENERGY did not, so the release's headline fault printed with
    // no byte offset and no miette caret while an ADD overflow printed one.
    // `error.rs` documents the position as supplied by the VM, so the
    // rustdoc and the site disagreed.
    // A partial sum leaves the range even though the exact total does not:
    // the sorted fold walks i64::MAX, then i64::MAX + 5, before -10 could
    // bring it back. Same shape as the energy_partial_overflow vector.
    let err = run_err(|b| {
        b.emit_push(3).emit_bqmx(Register(0));
        b.emit_push(2).emit_push(-10).emit_set_line(Register(0));
        b.emit_push(0)
            .emit_push(i64::MAX)
            .emit_set_line(Register(0));
        b.emit_push(1).emit_push(5).emit_set_line(Register(0));
        b.emit_push(3).emit_bsmx(Register(1));
        b.emit_push(0).emit_push(1).emit_set_line(Register(1));
        b.emit_push(1).emit_push(1).emit_set_line(Register(1));
        b.emit_push(2).emit_push(1).emit_set_line(Register(1));
        b.emit_energy(Register(0), Register(1));
        b.emit_halt();
    });
    match err {
        Error::ArithmeticOverflow { pos } => {
            assert!(
                pos.is_some(),
                "ENERGY must report the byte it failed at, not None"
            );
        }
        other => panic!("expected ArithmeticOverflow, got {other:?}"),
    }
}

#[test]
fn register_type_error_load_on_model() {
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_load(Register(0)); // r0 is a model, not int
        b.emit_halt();
    });
    assert!(matches!(err, Error::RegisterType { .. }));
}

#[test]
fn no_active_loop_next() {
    let err = run_err(|b| {
        b.emit_next(); // raw NEXT with no loop
        b.emit_halt();
    });
    assert!(matches!(err, Error::NoActiveLoop { .. }));
}

#[test]
fn index_out_of_bounds_vec_get() {
    let err = run_err(|b| {
        b.emit_vec_i(Register(0));
        b.emit_push(10).emit_vec_push(Register(0));
        b.emit_push(5).emit_vec_get(Register(0)); // index 5 out of bounds
        b.emit_halt();
    });
    assert!(matches!(err, Error::IndexOutOfBounds { .. }));
}

#[test]
fn jump_to_an_undefined_label_raises_invalid_label() {
    // `xqasm` refuses to assemble a jump to a label no `TARGET` defines, so
    // no vector can reach this; raw bytecode can. SPEC.md's Faults table:
    // `InvalidLabel` when a jump's label is absent from the jump table.
    let program = xqvm::Program::new(vec![0x01, 9, 0xFF]); // JUMP1 9; HALT
    let err = Vm::new().run(&program).expect_err("expected error");
    assert!(
        matches!(err, Error::InvalidLabel { label: 9, .. }),
        "expected InvalidLabel, got {err:?}"
    );
}

/// Every opcode that names a register and also pops, with its registers
/// numbered from r0.
fn register_and_pop_instructions() -> [Instruction; 22] {
    let reg = Register(0);
    let (model, indices, coeffs) = (Register(0), Register(1), Register(2));
    [
        Instruction::VecPush { reg },
        Instruction::VecGet { reg },
        Instruction::VecSet { reg },
        Instruction::GetLine { reg },
        Instruction::SetLine { reg },
        Instruction::AddLine { reg },
        Instruction::GetQuad { reg },
        Instruction::SetQuad { reg },
        Instruction::AddQuad { reg },
        Instruction::Resize { reg },
        Instruction::RowFind { reg },
        Instruction::ColFind { reg },
        Instruction::RowSum { reg },
        Instruction::ColSum { reg },
        Instruction::OneHotR { reg },
        Instruction::OneHotC { reg },
        Instruction::Exclude { reg },
        Instruction::Implies { reg },
        Instruction::Equality {
            model,
            indices,
            coeffs,
        },
        Instruction::AtLeast { model, indices },
        Instruction::AtLeastW {
            model,
            indices,
            coeffs,
        },
        Instruction::Reduce { model },
    ]
}

/// Run `instr` with an int in r0..r2 and `pushes` values on the stack.
fn run_on_int_registers(instr: Instruction, pushes: u8) -> Error {
    run_err(|b| {
        for r in 0..3 {
            b.emit_push(5).emit_stow(Register(r));
        }
        for _ in 0..pushes {
            b.emit_push(1);
        }
        b.emit(instr).emit_halt();
    })
}

#[test]
fn stack_underflow_beats_a_wrong_typed_register() {
    // SPEC.md's error precedence: operand pops come first, then the
    // allocation charge, then type and range validation. With one operand
    // too few, every register-naming opcode that pops raises StackUnderflow,
    // though its int register would also have been rejected. The vectors
    // pin one opcode per family (`*_short_stack_int_register`); this covers
    // all twenty-two.
    for instr in register_and_pop_instructions() {
        let StackEffect::Fixed { pops, .. } = instr.stack_effect() else {
            panic!("{} has no fixed pop count", instr.mnemonic());
        };
        let err = run_on_int_registers(instr, pops - 1);
        assert!(
            matches!(err, Error::StackUnderflow { .. }),
            "{}: expected StackUnderflow, got {err:?}",
            instr.mnemonic()
        );
        // With the stack full the same program reaches the type check, or
        // the charge ahead of it: the pops moved first, the check remains.
        let err = run_on_int_registers(instr, pops);
        assert!(
            matches!(
                err,
                Error::RegisterType { .. } | Error::MemoryLimitExceeded { .. }
            ),
            "{}: expected RegisterType, got {err:?}",
            instr.mnemonic()
        );
    }
}

#[test]
fn energy_reports_its_model_register_before_its_sample_register() {
    // METERING.md (Conformance): ENERGY validates its model register
    // completely before it looks at its sample register. With a sample in
    // r0 and an int in r1 both are ill-typed; the fault belongs to r0.
    let err = run_err(|b| {
        b.emit_push(4).emit_bsmx(Register(0));
        b.emit_push(5).emit_stow(Register(1));
        b.emit_energy(Register(0), Register(1)).emit_halt();
    });
    assert!(
        matches!(err, Error::RegisterType { reg: 0, .. }),
        "expected RegisterType on r0, got {err:?}"
    );
}

#[test]
fn equality_family_reports_its_indices_register_before_its_model() {
    // EQUALITY, ATLEAST and ATLEASTW read their vec operands before they
    // discriminate the model register. With ints in every register, the
    // fault names r1 (indices), not r0 (model).
    let (model, indices, coeffs) = (Register(0), Register(1), Register(2));
    for instr in [
        Instruction::Equality {
            model,
            indices,
            coeffs,
        },
        Instruction::AtLeast { model, indices },
        Instruction::AtLeastW {
            model,
            indices,
            coeffs,
        },
    ] {
        let err = run_on_int_registers(instr, 2);
        assert!(
            matches!(err, Error::RegisterType { reg: 1, .. }),
            "{}: expected RegisterType on r1, got {err:?}",
            instr.mnemonic()
        );
    }
}

// ---------------------------------------------------------------------------
// ONEHOT / EXCLUDE / IMPLIES constraints
//
// Stack convention (pops from top):
//   ONEHOT:  pop penalty (top), pop row -> apply constraint to grid row
//   EXCLUDE: pop penalty (top), pop j, pop i -> penalise x_i * x_j = 1
//   IMPLIES: pop penalty (top), pop j, pop i -> penalise x_i=1, x_j=0
//   RESIZE:  pop cols (top), pop rows -> set grid dimensions
// ---------------------------------------------------------------------------

#[test]
fn one_hot_constraint_adds_coefficients() {
    // Grid: 1 row x 3 cols. ONEHOT row 0 with penalty 1.
    // To call ONEHOT with row=0, penalty=1: push row=0 first, penalty=1 on top.
    let vm = run(|b| {
        b.emit_push(3).emit_bqmx(Register(0));
        // resize: push rows=1 first, cols=3 on top
        b.emit_push(1).emit_push(3).emit_resize(Register(0));
        // onehot: push row=0 first, penalty=1 on top
        b.emit_push(0).emit_push(1).emit_one_hot_r(Register(0));
        b.emit_halt();
    });
    let reg = vm.register(0);
    if let RegVal::Model(m) = reg {
        assert_eq!(m.get_linear(0), -1);
        assert_eq!(m.get_linear(1), -1);
        assert_eq!(m.get_linear(2), -1);
        assert_eq!(m.get_quad(0, 1), 2);
        assert_eq!(m.get_quad(0, 2), 2);
        assert_eq!(m.get_quad(1, 2), 2);
    } else {
        panic!("expected model register");
    }
}

#[test]
fn exclude_constraint_adds_coupling() {
    // exclude: i=1, j=2, penalty=5 -- push i=1, j=2, penalty=5 (penalty on top)
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(1)
            .emit_push(2)
            .emit_push(5)
            .emit_exclude(Register(0));
        b.emit_halt();
    });
    let reg = vm.register(0);
    if let RegVal::Model(m) = reg {
        assert_eq!(m.get_quad(1, 2), 5);
    } else {
        panic!("expected model register");
    }
}

#[test]
fn implies_constraint_adds_linear_and_coupling() {
    // implies: i=0, j=1, penalty=3 -> linear[0] += 3; quad[0,1] += -3
    // push i=0, j=1, penalty=3 (penalty on top)
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(0)
            .emit_push(1)
            .emit_push(3)
            .emit_implies(Register(0));
        b.emit_halt();
    });
    let reg = vm.register(0);
    if let RegVal::Model(m) = reg {
        assert_eq!(m.get_linear(0), 3);
        assert_eq!(m.get_quad(0, 1), -3);
    } else {
        panic!("expected model register");
    }
}

// ---------------------------------------------------------------------------
// Miscellaneous
// ---------------------------------------------------------------------------

#[test]
fn nop_does_nothing() {
    let vm = run(|b| {
        b.emit_push(42).emit_nop().emit_nop().emit_halt();
    });
    assert_eq!(vm.stack(), &[42]);
}

#[test]
fn halt_at_end_of_bytecode() {
    // No explicit HALT -- stream runs out, which is also fine.
    let vm = run(|b| {
        b.emit_push(1).emit_push(2).emit_add();
        // no halt -- just let stream end
    });
    assert_eq!(vm.stack(), &[3]);
}

#[test]
fn reset_clears_state() {
    let mut b = InstructionBuilder::new();
    b.emit_push(99).emit_halt();
    let bytecode = b.build().unwrap();

    let mut vm = Vm::new();
    vm.run(&bytecode).unwrap();
    assert_eq!(vm.stack(), &[99]);
    vm.reset();
    assert_eq!(vm.stack(), []);
}

#[test]
fn xqmx_integer_model() {
    // XQMX: pops k (top) then size. push size=2, k=3.
    let vm = run(|b| {
        b.emit_push(2).emit_push(3).emit_xqmx(Register(0)); // size=2, k=3
        b.emit_halt();
    });
    let reg = vm.register(0);
    if let RegVal::Model(m) = reg {
        assert_eq!(m.domain, Domain::Integer(3));
        assert_eq!(m.size, 2);
    } else {
        panic!("expected model register");
    }
}

#[test]
fn xqmx_minimum_k_is_two() {
    // k = 2 is the smallest legal integer domain ({0, 1}).
    let vm = run(|b| {
        b.emit_push(4).emit_push(2).emit_xqmx(Register(0));
        b.emit_halt();
    });
    if let RegVal::Model(m) = vm.register(0) {
        assert_eq!(m.domain, Domain::Integer(2));
        assert_eq!(m.size, 4);
    } else {
        panic!("expected model register");
    }
}

#[test]
fn xqmx_rejects_k_one() {
    // k is the number of values in {0, ..., k-1}, so k = 1 leaves a variable
    // with one value and no decision to make. Explicitly forbidden by the
    // spec.
    let err = run_err(|b| {
        b.emit_push(2).emit_push(1).emit_xqmx(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::InvalidIntegerK { k: 1, .. }),
        "expected InvalidIntegerK, got {err:?}"
    );
}

#[test]
fn xqmx_rejects_zero_k() {
    let err = run_err(|b| {
        b.emit_push(2).emit_push(0).emit_xqmx(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::InvalidIntegerK { k: 0, .. }),
        "expected InvalidIntegerK, got {err:?}"
    );
}

#[test]
fn xqmx_rejects_negative_k() {
    let err = run_err(|b| {
        b.emit_push(2).emit_push(-3).emit_xqmx(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::InvalidIntegerK { k: -3, .. }),
        "expected InvalidIntegerK, got {err:?}"
    );
}

#[test]
fn xsmx_allocates_integer_sample() {
    // XSMX: pops k (top) then size. Default values are zero, the bottom of
    // the domain {0, ..., k-1} for any k >= 2.
    let vm = run(|b| {
        b.emit_push(3).emit_push(4).emit_xsmx(Register(0));
        b.emit_halt();
    });
    if let RegVal::Sample(s) = vm.register(0) {
        assert_eq!(s.domain, Domain::Integer(4));
        assert_eq!(s.values, vec![0, 0, 0]);
    } else {
        panic!("expected sample register");
    }
}

#[test]
fn xsmx_rejects_k_below_two() {
    let err = run_err(|b| {
        b.emit_push(3).emit_push(1).emit_xsmx(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::InvalidIntegerK { k: 1, .. }),
        "expected InvalidIntegerK, got {err:?}"
    );
}

#[test]
fn resize_sets_grid_dims() {
    // RESIZE: pops cols (top) then rows. push rows=3, cols=3.
    let vm = run(|b| {
        b.emit_push(9).emit_bqmx(Register(0));
        b.emit_push(3).emit_push(3).emit_resize(Register(0));
        b.emit_halt();
    });
    let reg = vm.register(0);
    if let RegVal::Model(m) = reg {
        assert_eq!(m.rows, 3);
        assert_eq!(m.cols, 3);
    } else {
        panic!("expected model register");
    }
}

#[test]
fn row_sum_and_col_sum() {
    // 2x2 grid: linear[0]=1, [1]=2, [2]=3, [3]=4.
    // rowsum(0) = linear[0]+linear[1] = 1+2 = 3
    // colsum(1) = linear[1]+linear[3] = 2+4 = 6
    //
    // SETLINE pops val (top) then i. Push i first, val second.
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        // resize: rows=2, cols=2
        b.emit_push(2).emit_push(2).emit_resize(Register(0));
        // set linear[0]=1: push i=0, val=1
        b.emit_push(0).emit_push(1).emit_set_line(Register(0));
        // set linear[1]=2: push i=1, val=2
        b.emit_push(1).emit_push(2).emit_set_line(Register(0));
        // set linear[2]=3: push i=2, val=3
        b.emit_push(2).emit_push(3).emit_set_line(Register(0));
        // set linear[3]=4: push i=3, val=4
        b.emit_push(3).emit_push(4).emit_set_line(Register(0));
        b.emit_push(0).emit_row_sum(Register(0));
        b.emit_push(1).emit_col_sum(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[3, 6]);
}

#[test]
fn row_sum_past_i64_max_raises() {
    // A 1x3 row holding [i64::MAX, 1, -1]: the partial sum after the second
    // column leaves the range and must raise rather than wrap.
    //
    // The third term brings the exact total back to i64::MAX, so a wrapping
    // fold pushes the exactly correct answer and halts. Two terms would have
    // faulted under `ci-test`'s overflow checks either way and told the two
    // behaviours apart nowhere. The same row also pins the ascending
    // flat-index order: folded descending it never leaves the range.
    let err = run_err(|b| {
        b.emit_push(3).emit_bqmx(Register(0));
        b.emit_push(1).emit_push(3).emit_resize(Register(0));
        b.emit_push(0)
            .emit_push(i64::MAX)
            .emit_set_line(Register(0));
        b.emit_push(1).emit_push(1).emit_set_line(Register(0));
        b.emit_push(2).emit_push(-1).emit_set_line(Register(0));
        b.emit_push(0).emit_row_sum(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn col_sum_past_i64_min_raises() {
    // The negative mirror of `row_sum_past_i64_max_raises`, discriminating
    // the same way: a 3x1 column holding [i64::MIN, -1, 1], whose wrapping
    // fold walks i64::MIN -> i64::MAX -> i64::MIN and pushes the exactly
    // correct total.
    let err = run_err(|b| {
        b.emit_push(3).emit_bqmx(Register(0));
        b.emit_push(3).emit_push(1).emit_resize(Register(0));
        b.emit_push(0)
            .emit_push(i64::MIN)
            .emit_set_line(Register(0));
        b.emit_push(1).emit_push(-1).emit_set_line(Register(0));
        b.emit_push(2).emit_push(1).emit_set_line(Register(0));
        b.emit_push(0).emit_col_sum(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn row_sum_row_out_of_range_raises() {
    // The one valid row of a 1x3 grid is 0; row 1 addresses no line of the
    // grid and must raise rather than sum absent coefficients to 0.
    //
    // The grid is deliberately not square and the row deliberately inside the
    // column count, so this pins the extent that is actually addressed rather
    // than merely rejecting a large number: checking row 1 against the column
    // count would accept it, and against a square grid -- which is what every
    // earlier test here used -- the two are indistinguishable.
    let err = run_err(|b| {
        b.emit_push(3).emit_bqmx(Register(0));
        b.emit_push(1).emit_push(3).emit_resize(Register(0));
        b.emit_push(1).emit_row_sum(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { .. }),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn col_sum_col_out_of_range_raises() {
    // COLSUM had no fault coverage anywhere, on either identity. The one
    // valid column of a 3x1 grid is 0; column 1 addresses no line of it.
    //
    // Non-square for the same reason as `row_sum_row_out_of_range_raises`:
    // column 1 sits inside the row count, so this is the case that fails if
    // the column is checked against the wrong axis.
    let err = run_err(|b| {
        b.emit_push(3).emit_bqmx(Register(0));
        b.emit_push(3).emit_push(1).emit_resize(Register(0));
        b.emit_push(1).emit_col_sum(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 1,
                len: 1,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn col_sum_without_a_grid_raises() {
    // The other half of COLSUM's missing fault coverage: no RESIZE ran, so
    // there is no column to sum.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(0).emit_col_sum(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::InvalidGridDimensions { .. }),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn row_sum_without_a_grid_raises() {
    // No RESIZE ran, so there is no row to sum: raising matches ONEHOTR's
    // no-grid behaviour rather than pushing 0 from an empty reduction.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(0).emit_row_sum(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::InvalidGridDimensions { .. }),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn col_find_col_out_of_range_raises() {
    // Valid columns of a 2x2 grid are 0 and 1; column 5 must raise rather
    // than scan absent coefficients and push -1.
    let err = run_err(|b| {
        b.emit_push(4).emit_bsmx(Register(0));
        b.emit_push(2).emit_push(2).emit_resize(Register(0));
        b.emit_push(5).emit_push(1).emit_col_find(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { .. }),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn row_find_without_a_grid_raises() {
    // An ungridded scan used to answer -1, indistinguishable from a real
    // row that lacks the value; it now raises like the other grid opcodes.
    let err = run_err(|b| {
        b.emit_push(4).emit_bsmx(Register(0));
        b.emit_push(0).emit_push(1).emit_row_find(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::InvalidGridDimensions { .. }),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn row_find_and_col_find() {
    // 2x2 grid: [0]=10, [1]=20, [2]=30, [3]=10.
    // ROWFIND: pops value (top) then row -> push first col where match, or -1
    // rowfind(row=0, value=20) -> col=1
    // COLFIND: pops value (top) then col -> push first row where match, or -1
    // colfind(col=1, value=10) -> row=1
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(2).emit_push(2).emit_resize(Register(0));
        b.emit_push(0).emit_push(10).emit_set_line(Register(0));
        b.emit_push(1).emit_push(20).emit_set_line(Register(0));
        b.emit_push(2).emit_push(30).emit_set_line(Register(0));
        b.emit_push(3).emit_push(10).emit_set_line(Register(0));
        // rowfind: push row=0, value=20 on top
        b.emit_push(0).emit_push(20).emit_row_find(Register(0));
        // colfind: push col=1, value=10 on top
        b.emit_push(1).emit_push(10).emit_col_find(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[1, 1]);
}

#[test]
fn row_find_and_col_find_on_a_non_square_grid() {
    // A 2x3 grid holding 10 + its flat index:
    //   row 0: 10 11 12
    //   row 1: 13 14 15
    // On a square grid a row walked with a column's stride, or the reverse,
    // can land on the right cell by coincidence; here it cannot.
    let vm = run(|b| {
        b.emit_push(6).emit_bqmx(Register(0));
        b.emit_push(2).emit_push(3).emit_resize(Register(0));
        for k in 0..6 {
            b.emit_push(k).emit_push(10 + k).emit_set_line(Register(0));
        }
        b.emit_push(1).emit_push(14).emit_row_find(Register(0));
        b.emit_push(1).emit_push(10).emit_row_find(Register(0));
        b.emit_push(2).emit_push(15).emit_col_find(Register(0));
        b.emit_push(1).emit_push(11).emit_col_find(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[1, -1, 1, 0]);
}

#[test]
fn row_find_row_out_of_range_raises() {
    // Row 2 of a 2x3 grid does not exist but is a valid column, so this is
    // the case that passes if the row is checked against the wrong axis.
    // Before QUI-1165 nothing in the repository covered ROWFIND's check.
    let err = run_err(|b| {
        b.emit_push(6).emit_bsmx(Register(0));
        b.emit_push(2).emit_push(3).emit_resize(Register(0));
        b.emit_push(2).emit_push(1).emit_row_find(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 2,
                len: 2,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn col_find_col_out_of_range_on_a_non_square_grid_raises() {
    // The mirror: column 2 of a 3x2 grid does not exist but is a valid row.
    let err = run_err(|b| {
        b.emit_push(6).emit_bsmx(Register(0));
        b.emit_push(3).emit_push(2).emit_resize(Register(0));
        b.emit_push(2).emit_push(1).emit_col_find(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::IndexOutOfBounds {
                index: 2,
                len: 2,
                ..
            }
        ),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// New opcodes added in spec migration
// ---------------------------------------------------------------------------

#[test]
fn drop_marks_register_unset() {
    let vm = run(|b| {
        b.emit_push(42)
            .emit_stow(Register(3))
            .emit_drop(Register(3))
            .emit_halt();
    });
    assert_eq!(vm.register(3), &RegVal::Unset);
}

#[test]
fn sclr_clears_entire_stack() {
    let vm = run(|b| {
        b.emit_push(1)
            .emit_push(2)
            .emit_push(3)
            .emit_sclr()
            .emit_halt();
    });
    assert_eq!(vm.stack(), []);
}

#[test]
fn sqr_squares_top() {
    let vm = run(|b| {
        b.emit_push(7).emit_sqr().emit_halt();
    });
    assert_eq!(vm.stack(), &[49]);
}

#[test]
fn abs_positive_unchanged() {
    let vm = run(|b| {
        b.emit_push(5).emit_abs().emit_halt();
    });
    assert_eq!(vm.stack(), &[5]);
}

#[test]
fn abs_negative_becomes_positive() {
    let vm = run(|b| {
        b.emit_push(-9).emit_abs().emit_halt();
    });
    assert_eq!(vm.stack(), &[9]);
}

#[test]
fn min_returns_smaller() {
    let vm = run(|b| {
        b.emit_push(10).emit_push(3).emit_min().emit_halt();
    });
    assert_eq!(vm.stack(), &[3]);
}

#[test]
fn max_returns_larger() {
    let vm = run(|b| {
        b.emit_push(10).emit_push(3).emit_max().emit_halt();
    });
    assert_eq!(vm.stack(), &[10]);
}

#[test]
fn inc_adds_one() {
    let vm = run(|b| {
        b.emit_push(41).emit_inc().emit_halt();
    });
    assert_eq!(vm.stack(), &[42]);
}

#[test]
fn dec_subtracts_one() {
    let vm = run(|b| {
        b.emit_push(43).emit_dec().emit_halt();
    });
    assert_eq!(vm.stack(), &[42]);
}

#[test]
fn one_hot_scale_factors_are_validated_before_any_term_is_emitted() {
    // A 2x1 grid gives ONEHOTR one column, so the pair loop that consumes
    // 2 * penalty never runs; the 1x2 mirror does the same for ONEHOTC. Both
    // must still raise, because an expansion validates its scale factors
    // before it emits terms -- the rule `expand_equality` has always
    // followed. penalty = 2^62 doubles out of range while -penalty stays
    // inside it, so only the quadratic factor can be the one raising.
    #[expect(clippy::type_complexity, reason = "test table of builder closures")]
    let cases: [(&str, Box<dyn FnOnce(&mut InstructionBuilder)>); 2] = [
        (
            "ONEHOTR",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(2).emit_bqmx(Register(0));
                b.emit_push(2).emit_push(1).emit_resize(Register(0));
                b.emit_push(0)
                    .emit_push(1_i64 << 62)
                    .emit_one_hot_r(Register(0));
                b.emit_halt();
            }),
        ),
        (
            "ONEHOTC",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(2).emit_bqmx(Register(0));
                b.emit_push(1).emit_push(2).emit_resize(Register(0));
                b.emit_push(0)
                    .emit_push(1_i64 << 62)
                    .emit_one_hot_c(Register(0));
                b.emit_halt();
            }),
        ),
    ];
    for (name, build) in cases {
        let err = run_err(build);
        assert!(
            matches!(err, Error::ArithmeticOverflow { .. }),
            "{name}: expected ArithmeticOverflow, got {err:?}"
        );
    }
}

#[test]
fn one_hot_c_applies_column_constraint() {
    // 2x2 BQMX, apply one-hot over column 0 with penalty 1.
    // Variables: (0,0)=idx 0, (1,0)=idx 2.
    // Expected: linear[0] += -1, linear[2] += -1, quad(0,2) += 2.
    let vm = run(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(2).emit_push(2).emit_resize(Register(0));
        b.emit_push(0).emit_push(1).emit_one_hot_c(Register(0));
        b.emit_halt();
    });
    if let RegVal::Model(m) = vm.register(0) {
        assert_eq!(m.get_linear(0), -1);
        assert_eq!(m.get_linear(2), -1);
        assert_eq!(m.get_quad(0, 2), 2);
    } else {
        panic!("r0 should be a model");
    }
}

#[test]
fn one_hot_r_row_out_of_range_raises() {
    // The only row of a 1x4 grid is row 0. Row 2^62 used to pass
    // `usize::try_from` untouched, and `usize_row * cols` then wrapped to
    // exactly 0 -- so `release` wrote a clean-looking one-hot constraint onto
    // row 0 and halted successfully while `ci-test` panicked. Two answers to
    // one nine-instruction program, and neither was the `IndexOutOfBounds`
    // the spec requires.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(1).emit_push(4).emit_resize(Register(0));
        b.emit_push(1 << 62)
            .emit_push(1)
            .emit_one_hot_r(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { .. }),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn one_hot_r_row_at_grid_extent_raises() {
    // The only valid row of a 1x4 grid is 0, and row 2 does not wrap the way
    // 2^62 does -- this pins the extent rather than the multiply.
    //
    // The grid is deliberately not square and the row deliberately inside the
    // column count, so this pins the extent that is actually addressed rather
    // than merely rejecting a large number: checking row 2 against the column
    // count would accept it, and against a square grid, or a row larger than
    // both extents, the two are indistinguishable. `GridShape::row` is what
    // picks the axis, so this is the case that fails if it picks the wrong one.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(1).emit_push(4).emit_resize(Register(0));
        b.emit_push(2).emit_push(1).emit_one_hot_r(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { .. }),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn one_hot_c_col_at_grid_extent_raises() {
    // The mirror: a 4x1 grid whose only valid column is 0, with column 2
    // inside the row count, so checking against the row count would accept it.
    // `GridShape::column` picks the axis; this is the case that fails if it picks
    // the wrong one.
    //
    // A column cannot wrap the way a row can -- nothing multiplies by it --
    // but the address is `ri * cols + col`, so an out-of-extent column still
    // lands outside the column it named, aliasing another column's variables
    // or reaching past `size` entirely. Coefficients accumulate into a sparse
    // map that grows to fit whatever index it is handed, so the old code
    // minted those entries and halted successfully.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(4).emit_push(1).emit_resize(Register(0));
        b.emit_push(2).emit_push(1).emit_one_hot_c(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { .. }),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

#[test]
fn stack_overflow_at_8192() {
    // Push 8193 values: the 8193rd push should trigger StackOverflow.
    let err = run_err(|b| {
        // Loop: push counter from 0 to 8192 (8193 pushes total).
        b.emit_push(0).emit_push(8193).emit_range();
        b.emit_push(0); // push inside the loop body
        b.emit_next().emit_halt();
    });
    assert!(matches!(err, Error::StackOverflow { .. }));
}

// ---------------------------------------------------------------------------
// Allocation budget
// ---------------------------------------------------------------------------

/// Build bytecode and run it on a VM with the given allocation budget.
/// Returns the VM and the run result so both state and error can be asserted.
fn run_with_memory_limit(
    limit: u64,
    build: impl FnOnce(&mut InstructionBuilder),
) -> (Vm, Result<(), Error>) {
    let mut b = InstructionBuilder::new();
    build(&mut b);
    let bytecode = b.build().expect("builder build");
    let mut vm = Vm::new();
    vm.set_memory_limit(limit);
    let result = vm.run(&bytecode);
    (vm, result)
}

#[test]
fn bsmx_beyond_the_budget_allocates_nothing() {
    // The reported case: a three-instruction program asks for a 1 GiB sample.
    let (vm, result) = run_with_memory_limit(1 << 20, |b| {
        b.emit_push(1 << 27).emit_bsmx(Register(0)).emit_halt();
    });
    let err = result.expect_err("expected the budget to reject the allocation");
    assert!(
        matches!(err, Error::MemoryLimitExceeded { .. }),
        "expected MemoryLimitExceeded, got {err:?}"
    );
    assert_eq!(
        vm.register(0),
        &RegVal::Unset,
        "a rejected allocator must not write its register"
    );
    assert_eq!(vm.memory_used(), 0, "a rejected charge must not be kept");
}

#[test]
fn sample_allocators_charge_eight_bytes_per_variable() {
    for (name, build) in [
        (
            "BSMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(100).emit_bsmx(Register(0)).emit_halt();
            }) as Box<dyn FnOnce(&mut InstructionBuilder)>,
        ),
        (
            "SSMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(100).emit_ssmx(Register(0)).emit_halt();
            }),
        ),
        (
            "XSMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(100)
                    .emit_push(2)
                    .emit_xsmx(Register(0))
                    .emit_halt();
            }),
        ),
    ] {
        let (vm, result) = run_with_memory_limit(1 << 20, build);
        result.unwrap_or_else(|e| panic!("{name} within budget should run: {e}"));
        assert_eq!(vm.memory_used(), 800, "{name} should charge 100 * 8 bytes");
    }
}

#[test]
fn the_default_budget_rejects_an_allocation_larger_than_itself() {
    // Every other budget test installs a reduced limit, so nothing pinned
    // the shipped default. 2^30 variables at VARIABLE_BYTES each is 8 GiB
    // against the 1 GiB default: three instructions from a signed account.
    //
    // The identity is `MemoryLimitExceeded`, not `InvalidAllocation`. The
    // size is a valid allocation request that is merely too large, and the
    // charge is taken off the `i64` before the `usize` conversion so the
    // answer is the same on wasm32, where the conversion would otherwise
    // decide it.
    let mut b = InstructionBuilder::new();
    b.emit_push(1 << 30).emit_bqmx(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    let err = vm
        .run(&bytecode)
        .expect_err("expected the default budget to reject the allocation");
    assert!(
        matches!(
            err,
            Error::MemoryLimitExceeded {
                requested: 8_589_934_592,
                used: 0,
                limit: 1_073_741_824,
                ..
            }
        ),
        "expected MemoryLimitExceeded, got {err:?}"
    );
    assert_eq!(vm.memory_used(), 0, "a refused charge may not be banked");
}

#[test]
fn a_size_past_the_maximum_is_not_an_allocation_at_any_budget() {
    // The case the maximum exists for (QUI-1315). Below a 32 GiB budget the
    // charge refuses first and the test above is what happens; raise the
    // budget past what 2^32 variables cost and the charge is paid, leaving
    // the size itself to be judged.
    //
    // Before the maximum, that judgement was the `usize` conversion, so the
    // same three instructions gave two answers: `InvalidAllocation` on
    // wasm32 where `usize` is 32 bits, and a sparse model on a 64-bit host.
    // wasm32 is
    // the target the pallet executes in, so the split ran between a chain
    // node and every other machine replaying the same bytecode.
    //
    // Nothing is allocated on the success path either: `XqmxModel` is
    // sparse and stores the size as a number, which is exactly why the
    // 64-bit host accepted this and why the divergence was silent.
    let (vm, result) = run_with_memory_limit(64 << 30, |b| {
        b.emit_push(xqvm::MAX_ALLOCATION_SIZE + 1)
            .emit_bqmx(Register(0))
            .emit_halt();
    });
    let err = result.expect_err("expected a size past the maximum to be refused");
    assert!(
        matches!(err, Error::InvalidAllocation { size, .. } if size == 4_294_967_296),
        "expected InvalidAllocation carrying the pushed i64, got {err:?}"
    );
    assert_eq!(
        vm.memory_used(),
        34_359_738_368,
        "the charge precedes the range check, so it stays banked"
    );
}

#[test]
fn a_size_at_the_maximum_is_an_allocation() {
    // The other half of the boundary. One less than the size above is
    // admitted, so the maximum is a boundary rather than a ban on large
    // models, and the `usize` conversion left in `allocation_size` has
    // nothing to refuse on any target the toolchain supports.
    let (_vm, result) = run_with_memory_limit(64 << 30, |b| {
        b.emit_push(xqvm::MAX_ALLOCATION_SIZE)
            .emit_bqmx(Register(0))
            .emit_halt();
    });
    result.expect("expected the maximum itself to be an allocation");
}

#[test]
fn growing_a_model_past_the_maximum_is_not_an_allocation() {
    // The maximum bounds the allocator operand (QUI-1315); this is the same
    // bound applied to a model that grows after it was allocated. `REDUCE`
    // appends one auxiliary variable, so a model already sitting at the
    // maximum has nowhere to put it.
    //
    // The unchecked `model.size += 1` this replaces was justified by the
    // allocation budget, which bounds a model in bytes and not in the
    // executing target's `usize`. `MAX_ALLOCATION_SIZE` is `u32::MAX`, which
    // on wasm32 is also `usize::MAX`, so that addition trapped or wrapped to
    // zero on the one target the pallet runs in, while a 64-bit host grew the
    // model to 2^32 and carried on. The native suite cannot observe the trap;
    // what it can pin is that the size is now refused by name everywhere.
    let (_vm, result) = run_with_memory_limit(64 << 30, |b| {
        b.emit_push(xqvm::MAX_ALLOCATION_SIZE)
            .emit_bqmx(Register(0))
            .emit_push(0)
            .emit_push(1)
            .emit_push(5)
            .emit(Instruction::Reduce { model: Register(0) })
            .emit_halt();
    });
    let err = result.expect_err("expected growth past the maximum to be refused");
    assert!(
        matches!(err, Error::InvalidAllocation { size, .. } if size == 4_294_967_296),
        "expected InvalidAllocation carrying the grown size, got {err:?}"
    );
}

#[test]
fn growing_a_model_onto_the_maximum_is_an_allocation() {
    // The other half of the boundary. One variable below the maximum,
    // `REDUCE` lands exactly on it and is admitted, so the bound is a
    // boundary rather than a ban on growing a large model.
    let (_vm, result) = run_with_memory_limit(64 << 30, |b| {
        b.emit_push(xqvm::MAX_ALLOCATION_SIZE - 1)
            .emit_bqmx(Register(0))
            .emit_push(0)
            .emit_push(1)
            .emit_push(5)
            .emit(Instruction::Reduce { model: Register(0) })
            .emit_halt();
    });
    result.expect("expected growth onto the maximum to be an allocation");
}

#[test]
fn an_equality_index_past_the_maximum_is_not_an_allocation() {
    // `EQUALITY` grows the model to cover the largest index it was handed, so
    // that index is a size and the maximum applies to it.
    //
    // It used to be narrowed with `usize::try_from(..).ok()` and a failure
    // collapsed it to zero. On wasm32 an index past a 32-bit width therefore
    // charged nothing and fell through to `IndexOutOfBounds`, while a 64-bit
    // host charged the full growth and raised `MemoryLimitExceeded`. That split was reachable at the shipped default
    // budget, unlike the allocator operand's, which needs a host to raise the
    // budget past 32 GiB first.
    //
    // The budget here pays the ~34 GiB growth charge, so what the run reaches
    // is the range check rather than the budget.
    let (_vm, result) = run_with_memory_limit(64 << 30, |b| {
        b.emit_push(1).emit_bqmx(Register(0));
        b.emit_vec_i(Register(1)).emit_vec_i(Register(2));
        b.emit_push(xqvm::MAX_ALLOCATION_SIZE)
            .emit_vec_push(Register(1));
        b.emit_push(1).emit_vec_push(Register(2));
        b.emit_push(1).emit_push(1).emit(Instruction::Equality {
            model: Register(0),
            indices: Register(1),
            coeffs: Register(2),
        });
        b.emit_halt();
    });
    let err = result.expect_err("expected the grown size to be refused");
    assert!(
        matches!(err, Error::InvalidAllocation { size, .. } if size == 4_294_967_296),
        "expected InvalidAllocation carrying the grown size, got {err:?}"
    );
}

#[test]
fn model_allocators_charge_their_declared_size() {
    // A model stores coefficients sparsely, but its declared size is an
    // obligation every consumer has to materialise, so it is charged.
    let (_vm, result) = run_with_memory_limit(1 << 20, |b| {
        b.emit_push(1 << 30).emit_bqmx(Register(0)).emit_halt();
    });
    assert!(matches!(
        result.expect_err("expected the budget to reject the declaration"),
        Error::MemoryLimitExceeded { .. }
    ));
}

#[test]
fn a_negative_allocator_size_is_not_an_allocation() {
    // `PUSH -1 / BQMX r0 / HALT` used to halt Ok with an empty model: the
    // size went through `usize::try_from(..).unwrap_or(0)`, so a negative
    // value became zero, charged nothing, and installed a model the program
    // never asked for. All six allocators share the operand, so all six are
    // pinned here.
    #[expect(clippy::type_complexity, reason = "test table of builder closures")]
    let cases: [(&str, Box<dyn FnOnce(&mut InstructionBuilder)>); 6] = [
        (
            "BQMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(-1).emit_bqmx(Register(0)).emit_halt();
            }),
        ),
        (
            "SQMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(-1).emit_sqmx(Register(0)).emit_halt();
            }),
        ),
        (
            "XQMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(-1)
                    .emit_push(2)
                    .emit_xqmx(Register(0))
                    .emit_halt();
            }),
        ),
        (
            "BSMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(-1).emit_bsmx(Register(0)).emit_halt();
            }),
        ),
        (
            "SSMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(-1).emit_ssmx(Register(0)).emit_halt();
            }),
        ),
        (
            "XSMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(-1)
                    .emit_push(2)
                    .emit_xsmx(Register(0))
                    .emit_halt();
            }),
        ),
    ];
    for (name, build) in cases {
        let (vm, result) = run_with_memory_limit(1 << 20, build);
        let err = result.expect_err("expected a negative size to be rejected");
        assert!(
            matches!(err, Error::InvalidAllocation { size: -1, .. }),
            "{name}: expected InvalidAllocation, got {err:?}"
        );
        assert_eq!(
            vm.register(0),
            &RegVal::Unset,
            "{name}: a rejected allocator must not write its register"
        );
        assert_eq!(
            vm.memory_used(),
            0,
            "{name}: a rejected size must not be charged"
        );
    }
}

#[test]
fn an_allocator_size_is_charged_before_it_is_narrowed() {
    // The order the fault identity rests on: validate the sign, charge off
    // the `i64`, then convert to `usize`. A size that overflows a 32-bit
    // `usize` must therefore raise `MemoryLimitExceeded` and not
    // `InvalidAllocation`, so wasm32 and a native node agree. On a 64-bit
    // host the conversion always succeeds, so the budget is the only thing
    // that can reject this program -- which is exactly the property under
    // test.
    let (vm, result) = run_with_memory_limit(1 << 20, |b| {
        b.emit_push(1_i64 << 33).emit_bqmx(Register(0)).emit_halt();
    });
    let err = result.expect_err("expected the budget to reject the allocation");
    assert!(
        matches!(err, Error::MemoryLimitExceeded { .. }),
        "expected MemoryLimitExceeded, got {err:?}"
    );
    assert_eq!(vm.memory_used(), 0);
}

#[test]
fn a_zero_size_allocation_is_still_an_allocation() {
    // Zero is a valid, free allocation: the guard rejects sizes that are not
    // allocations, not empty ones.
    let vm = run(|b| {
        b.emit_push(0).emit_bqmx(Register(0)).emit_halt();
    });
    assert!(matches!(vm.register(0), &RegVal::Model(_)));
    assert_eq!(vm.memory_used(), 0);
}

#[test]
fn integer_k_is_rejected_before_the_budget_is_charged() {
    // Error precedence: an invalid domain is a program error regardless of
    // the budget, so it must win over the allocation charge.
    let (_vm, result) = run_with_memory_limit(8, |b| {
        b.emit_push(1 << 30)
            .emit_push(1)
            .emit_xsmx(Register(0))
            .emit_halt();
    });
    assert!(matches!(
        result.expect_err("expected an error"),
        Error::InvalidIntegerK { .. }
    ));
}

#[test]
fn integer_k_is_rejected_before_the_allocation_size() {
    // Error precedence between the two allocator preconditions, now that
    // both exist. `spec/xqvm/SPEC.md` and `ISA.md` state it: for the
    // integer allocators the domain width `k` is validated before the size.
    // `PUSH -1 / PUSH 1 / XQMX r0` is invalid twice over and must report the
    // `k` fault.
    for (name, build) in [
        (
            "XQMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(-1)
                    .emit_push(1)
                    .emit_xqmx(Register(0))
                    .emit_halt();
            }) as Box<dyn FnOnce(&mut InstructionBuilder)>,
        ),
        (
            "XSMX",
            Box::new(|b: &mut InstructionBuilder| {
                b.emit_push(-1)
                    .emit_push(1)
                    .emit_xsmx(Register(0))
                    .emit_halt();
            }),
        ),
    ] {
        let err = run_err(build);
        assert!(
            matches!(err, Error::InvalidIntegerK { k: 1, .. }),
            "{name}: expected InvalidIntegerK, got {err:?}"
        );
    }
}

#[test]
fn vec_push_is_charged_on_growth() {
    // Four elements fit in a 64-byte budget at 16 bytes each; the fifth does not.
    let (vm, result) = run_with_memory_limit(64, |b| {
        b.emit_vec_i(Register(0));
        for i in 0..5 {
            b.emit_push(i).emit_vec_push(Register(0));
        }
        b.emit_halt();
    });
    assert!(matches!(
        result.expect_err("expected the fifth push to exhaust the budget"),
        Error::MemoryLimitExceeded { .. }
    ));
    if let RegVal::VecInt(v) = vm.register(0) {
        assert_eq!(v.len(), 4, "the four charged pushes should have landed");
    } else {
        panic!("r0 should be a vec<int>");
    }
}

#[test]
fn equality_expansion_is_charged_before_it_expands() {
    // EQUALITY writes one quadratic term per pair of indices: 200 indices cost
    // 19,900 terms, built by a program of 400 pushes. Charged up front, so the
    // model is left untouched when the budget cannot cover it.
    let n = 200i64;
    let (vm, result) = run_with_memory_limit(1 << 14, |b| {
        b.emit_push(n).emit_bqmx(Register(0));
        b.emit_vec_i(Register(1)).emit_vec_i(Register(2));
        for i in 0..n {
            b.emit_push(i).emit_vec_push(Register(1));
            b.emit_push(1).emit_vec_push(Register(2));
        }
        b.emit_push(1).emit_push(1).emit(Instruction::Equality {
            model: Register(0),
            indices: Register(1),
            coeffs: Register(2),
        });
        b.emit_halt();
    });
    assert!(matches!(
        result.expect_err("expected the expansion to exceed the budget"),
        Error::MemoryLimitExceeded { .. }
    ));
    if let RegVal::Model(m) = vm.register(0) {
        assert_eq!(
            m.quadratic_len(),
            0,
            "a rejected expansion must not write coefficients"
        );
    } else {
        panic!("r0 should be a model");
    }
}

#[test]
fn at_least_w_weight_sum_past_i64_max_raises() {
    // The weight sum is program-controlled; a sum past the range must raise
    // rather than derive the slack count from a wrapped excess.
    //
    // The operands discriminate rather than merely agree. Three weights of
    // 2^62 wrap to -2^62, which makes the excess negative, allocates no
    // slack variables, and -- with a penalty of 0 -- emits nothing, so the
    // wrapping build HALTs successfully with a size-3 all-zero model. That
    // is the silently wrong answer this release exists to close, and a
    // weight pair that faulted on the wrapping build too would not have
    // told the two behaviours apart.
    let err = run_err(|b| {
        b.emit_push(3).emit_bqmx(Register(0));
        b.emit_vec_i(Register(1));
        b.emit_push(0).emit_vec_push(Register(1));
        b.emit_push(1).emit_vec_push(Register(1));
        b.emit_push(2).emit_vec_push(Register(1));
        b.emit_vec_i(Register(2));
        for _ in 0..3 {
            b.emit_push(1_i64 << 62).emit_vec_push(Register(2));
        }
        b.emit_push(1_i64 << 61)
            .emit_push(0)
            .emit(Instruction::AtLeastW {
                model: Register(0),
                indices: Register(1),
                coeffs: Register(2),
            });
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn one_hot_r_over_a_huge_grid_is_rejected() {
    // ONEHOTR expands O(cols^2) terms in a single step. Without the budget
    // this runs until the host dies; with it the instruction is rejected
    // before expanding.
    //
    // The grid here is legitimately oversized rather than degenerate: the
    // model declares 4096 variables and the grid describes exactly those
    // 4096 cells, so RESIZE accepts it and the budget is what stops the
    // expansion. Before RESIZE bounded its extents this test used a size-4
    // model resized to `1 x 2^20`, which now fails one instruction earlier
    // with a better identity and would no longer reach the expansion at all.
    let (vm, result) = run_with_memory_limit(1 << 20, |b| {
        b.emit_push(4096).emit_bqmx(Register(0));
        b.emit_push(1).emit_push(4096).emit_resize(Register(0));
        b.emit_push(0).emit_push(1).emit_one_hot_r(Register(0));
        b.emit_halt();
    });
    assert!(matches!(
        result.expect_err("expected the expansion to exceed the budget"),
        Error::MemoryLimitExceeded { .. }
    ));
    assert_eq!(
        vm.memory_used(),
        4096 * 8,
        "the allocation is charged and the expansion is not, so nothing past \
         the 4096 declared variables was spent"
    );
}

#[test]
fn one_hot_c_over_a_huge_grid_is_rejected() {
    // The mirror on a 4096 x 1 grid: ONEHOTC expands O(rows^2) terms, and
    // its charge is sized from `rows` by hand before the grid is checked, so
    // this is the case that fails if it reads `cols` instead.
    let (vm, result) = run_with_memory_limit(1 << 20, |b| {
        b.emit_push(4096).emit_bqmx(Register(0));
        b.emit_push(4096).emit_push(1).emit_resize(Register(0));
        b.emit_push(0).emit_push(1).emit_one_hot_c(Register(0));
        b.emit_halt();
    });
    assert!(matches!(
        result.expect_err("expected the expansion to exceed the budget"),
        Error::MemoryLimitExceeded { .. }
    ));
    assert_eq!(
        vm.memory_used(),
        4096 * 8,
        "the allocation is charged and the expansion is not, so nothing past \
         the 4096 declared variables was spent"
    );
}

// ---------------------------------------------------------------------------
// RESIZE extent bound
// ---------------------------------------------------------------------------

#[test]
fn resize_beyond_the_register_size_is_rejected() {
    // The twenty-two byte reproducer. A size-4 model resized to `1 x 2^62`
    // makes the ROWSUM that follows scan 2^62 cells for one metered step,
    // charging nothing: a caller pre-paying ten steps buys an execution that
    // never finishes. The grid describes cells the model never declared, so
    // RESIZE rejects it.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(1).emit_push(1 << 62).emit_resize(Register(0));
        b.emit_push(0).emit_row_sum(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::InvalidGridDimensions {
                rows: 1,
                cols: 4_611_686_018_427_387_904,
                ..
            }
        ),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn resize_to_exactly_the_register_size_is_accepted() {
    let vm = run(|b| {
        b.emit_push(6).emit_bqmx(Register(0));
        b.emit_push(2).emit_push(3).emit_resize(Register(0));
        b.emit_push(1).emit_row_sum(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn resize_may_leave_variables_outside_the_grid() {
    // The bound is `<=`, not `==`. EQUALITY, ATLEAST, ATLEASTW and REDUCE
    // append slack and auxiliary variables past the grid, so a model whose
    // size exceeds its extent is the normal state after any of them and a
    // later RESIZE must still be allowed.
    let vm = run(|b| {
        b.emit_push(10).emit_bqmx(Register(0));
        b.emit_push(2).emit_push(3).emit_resize(Register(0));
        b.emit_push(1).emit_row_sum(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn resize_bounds_a_sample_by_its_value_count() {
    let err = run_err(|b| {
        b.emit_push(4).emit_bsmx(Register(0));
        b.emit_push(3).emit_push(3).emit_resize(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::InvalidGridDimensions {
                rows: 3,
                cols: 3,
                ..
            }
        ),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn a_host_supplied_grid_with_an_unaddressable_extent_is_rejected() {
    // `RESIZE` cannot produce `rows * cols` overflow any more, and `xqffi`
    // rejects it at construction (QUI-1164), but `rows` and `cols` are public
    // fields, so a Rust embedder can still install one directly. That keeps
    // the addressability check in `GridShape::line_index` the guard that stops
    // `GridLine::cells` in the read-only grid handlers from overflowing.
    // Deleting it turns this case into a `ci-test` panic and a `release` wrap.
    let mut model = xqvm::XqmxModel::new(Domain::Binary, 4);
    model.rows = usize::MAX / 2;
    model.cols = 8;

    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_row_sum(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_register(0, RegVal::Model(model));
    let err = vm.run(&bytecode).expect_err("expected error");
    assert!(
        matches!(err, Error::InvalidGridDimensions { .. }),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn a_host_supplied_grid_wider_than_the_model_is_rejected_before_it_is_written() {
    // The sibling above overflows `rows * cols`; this one does not. A 2x3 grid
    // on a 4-variable model multiplies to 6, well inside `usize`, and every
    // index it produces is a plain in-range `usize` -- so the addressability
    // arm alone accepts it and row 1 addresses flat indices 3, 4 and 5. Only
    // index 3 is a variable the model declared.
    //
    // `RESIZE` bounds `rows * cols <= size`, so no bytecode can build this
    // model, and `xqffi` refuses to (QUI-1164); a Rust embedder installing
    // one directly still can. ONEHOTR then *writes*, and
    // `XqmxModel::checked_add_linear`/`checked_add_quad` grow a sparse map with
    // no bound of their own, so without the `size` half of the check the VM
    // would mint `linear[4]`, `linear[5]` and the pairs among them out of
    // nothing and halt successfully -- a model that solves cleanly and answers
    // wrongly, which is the failure QUI-1107 exists to remove.
    let mut model = xqvm::XqmxModel::new(Domain::Binary, 4);
    model.rows = 2;
    model.cols = 3;

    let mut b = InstructionBuilder::new();
    b.emit_push(1)
        .emit_push(1)
        .emit_one_hot_r(Register(0))
        .emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_register(0, RegVal::Model(model));
    let err = vm.run(&bytecode).expect_err("expected error");
    assert!(
        matches!(
            err,
            Error::InvalidGridDimensions {
                rows: 2,
                cols: 3,
                ..
            }
        ),
        "expected InvalidGridDimensions {{ rows: 2, cols: 3 }}, got {err:?}"
    );
}

#[test]
fn the_budget_is_cumulative_across_reallocations() {
    // Repeatedly overwriting the same register still spends budget: bytes are
    // charged when allocated and never refunded, so an allocate-and-discard
    // loop cannot outlive the bound.
    let (vm, result) = run_with_memory_limit(1000, |b| {
        b.emit_push(0).emit_push(10).emit_range();
        b.emit_push(50).emit_bsmx(Register(0));
        b.emit_next().emit_halt();
    });
    assert!(matches!(
        result.expect_err("expected the loop to exhaust the budget"),
        Error::MemoryLimitExceeded { .. }
    ));
    assert_eq!(
        vm.memory_used(),
        800,
        "two 400-byte samples should have been charged before the third failed"
    );
}

#[test]
fn memory_limit_error_is_distinguishable_from_the_step_limit() {
    let mut b = InstructionBuilder::new();
    b.emit_push(1 << 27).emit_bsmx(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_step_limit(10);
    vm.set_memory_limit(1 << 20);
    let err = vm.run(&bytecode).expect_err("expected an error");
    match err {
        Error::MemoryLimitExceeded {
            pos,
            requested,
            used,
            limit,
        } => {
            // PUSH 1<<27 encodes as a five-byte PUSH4, so BSMX starts at 5.
            assert_eq!(pos, 5, "should point at the BSMX instruction");
            assert_eq!(requested, (1 << 27) * 8);
            assert_eq!(used, 0);
            assert_eq!(limit, 1 << 20);
        }
        other => panic!("expected MemoryLimitExceeded, got {other:?}"),
    }
}

#[test]
fn each_run_starts_with_a_fresh_budget() {
    let mut b = InstructionBuilder::new();
    b.emit_push(100).emit_bsmx(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_memory_limit(1000);
    vm.run(&bytecode).expect("first run");
    assert_eq!(vm.memory_used(), 800);
    vm.run(&bytecode)
        .expect("second run should not inherit the first run's charge");
    assert_eq!(vm.memory_used(), 800);
    vm.reset();
    assert_eq!(vm.memory_used(), 0);
}

#[test]
fn the_default_budget_admits_ordinary_programs() {
    // A 100,000-variable sample is 800 KB: comfortably inside the 1 GiB default.
    let vm = run(|b| {
        b.emit_push(100_000).emit_bsmx(Register(0)).emit_halt();
    });
    assert_eq!(vm.memory_limit(), 1 << 30);
    assert_eq!(vm.memory_used(), 800_000);
}

#[test]
fn reentrant_iter_copies_are_charged() {
    // A loop frame is only popped by `NEXT`, so a back-edge that re-enters an
    // `ITER` piles up one copy of the slice per execution -- growth the step
    // limit alone bounds only at 8 bytes per element per step.
    let (vm, result) = run_with_memory_limit(4096, |b| {
        b.emit_vec_i(Register(0));
        for i in 0..64 {
            b.emit_push(i).emit_vec_push(Register(0));
        }
        let top = b.label();
        b.place(top).expect("place label");
        b.emit_push(0).emit_push(64).emit_iter(Register(0));
        b.emit_jump(top);
        b.emit_halt();
    });
    assert!(
        matches!(
            result.expect_err("expected the accumulating copies to exhaust the budget"),
            Error::MemoryLimitExceeded { .. }
        ),
        "re-entrant ITER copies must be charged"
    );
    assert!(
        vm.memory_used() > 1024,
        "the charge should cover more than the 64 vec pushes, got {}",
        vm.memory_used()
    );
}

// ---------------------------------------------------------------------------
// Model accumulation order (spec/xqvm/HLF.md, "Accumulation order")
// ---------------------------------------------------------------------------

#[test]
fn model_terms_iterate_in_sorted_key_order() {
    // The spec makes sorted key order normative for every reduction over a
    // model's sparse tables, because insertion order is a property of the
    // program's history rather than of the model. BTreeMap gives that for
    // free today; this pins it so a swap to a hash container cannot pass
    // silently.
    let mut model = xqvm::XqmxModel::new(Domain::Binary, 8);
    for i in [5_usize, 0, 3, 1] {
        model.set_linear(i, 1);
    }
    for (i, j) in [(2_usize, 3_usize), (0, 1), (1, 2)] {
        model.set_quad(i, j, 1);
    }

    let linear: Vec<usize> = model.iter_linear().map(|(i, _)| i).collect();
    let quadratic: Vec<(usize, usize)> = model.iter_quadratic().map(|(i, j, _)| (i, j)).collect();

    assert_eq!(linear, vec![0, 1, 3, 5]);
    assert_eq!(quadratic, vec![(0, 1), (1, 2), (2, 3)]);
}

#[test]
fn energy_folds_in_sorted_order_even_when_that_is_the_order_that_faults() {
    // linear = {0: i64::MAX, 1: 5, 2: -10} over an all-ones sample. The
    // exact total, i64::MAX - 5, is representable; the sorted fold reaches
    // it through i64::MAX + 5, which is not.
    //
    // The terms are written 2, 0, 1 so insertion order and sorted order
    // disagree, which makes one program pin both rules at once: an
    // insertion-order fold walks -10 -> i64::MAX - 10 -> i64::MAX - 5 and
    // never leaves the range, so it succeeds where the normative sorted
    // fold raises.
    let err = run_err(|b| {
        b.emit_push(3).emit_bqmx(Register(0));
        b.emit_push(2).emit_push(-10).emit_set_line(Register(0));
        b.emit_push(0)
            .emit_push(i64::MAX)
            .emit_set_line(Register(0));
        b.emit_push(1).emit_push(5).emit_set_line(Register(0));
        b.emit_push(3).emit_bsmx(Register(1));
        for i in 0..3 {
            b.emit_push(i).emit_push(1).emit_set_line(Register(1));
        }
        b.emit_energy(Register(0), Register(1)).emit_halt();
    });
    assert!(
        matches!(err, Error::ArithmeticOverflow { .. }),
        "expected ArithmeticOverflow, got {err:?}"
    );
}

#[test]
fn energy_is_independent_of_the_order_terms_were_added() {
    // Two programs that build the same model by different routes must
    // produce the same energy -- the property sorted-order accumulation
    // exists to guarantee.
    let mut forward = xqvm::XqmxModel::new(Domain::Binary, 4);
    let mut reverse = xqvm::XqmxModel::new(Domain::Binary, 4);
    for i in 0..4_usize {
        forward.set_linear(i, i64::try_from(i).expect("index fits i64") + 1);
    }
    for i in (0..4_usize).rev() {
        reverse.set_linear(i, i64::try_from(i).expect("index fits i64") + 1);
    }

    let sample = [1_i64, 1, 1, 1];
    assert_eq!(
        forward.energy(&sample).expect("forward energy"),
        reverse.energy(&sample).expect("reverse energy")
    );
}

// ---------------------------------------------------------------------------
// OUTPUT and INPUT charge for the copy they make
// ---------------------------------------------------------------------------

#[test]
fn output_charges_for_the_copy_it_hands_the_host() {
    // The output slots survive the run, so the copy is live memory the host
    // holds on to. Charging it is what stops a program from spending the
    // budget once and then handing back an unbounded multiple of it.
    let mut b = InstructionBuilder::new();
    b.emit_push(128).emit_bsmx(Register(0));
    b.emit_push(0).emit_output(Register(0));
    b.emit_push(1).emit_output(Register(0));
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_output_slots(4);
    vm.run(&bytecode).expect("vm run");
    assert_eq!(
        vm.memory_used(),
        3 * 128 * 8,
        "the 128-value sample plus two copies of it"
    );
}

#[test]
fn repeated_output_of_one_register_exhausts_the_budget() {
    // The amplification: one allocation that spends the budget exactly, then
    // one OUTPUT per slot. Before the charge site the copies were free and
    // sixteen slots turned a 1 GiB budget into roughly 17 GiB resident with
    // `memory_used()` unchanged.
    let mut b = InstructionBuilder::new();
    b.emit_push(128).emit_bsmx(Register(0));
    b.emit_push(0).emit_output(Register(0));
    b.emit_push(1).emit_output(Register(0));
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_output_slots(4);
    // Exactly enough for the allocation and one copy of it.
    vm.set_memory_limit(2 * 128 * 8);
    let err = vm
        .run(&bytecode)
        .expect_err("expected the second copy to fail");
    assert!(
        matches!(err, Error::MemoryLimitExceeded { .. }),
        "expected MemoryLimitExceeded, got {err:?}"
    );
    assert_eq!(vm.memory_used(), 2 * 128 * 8);
}

#[test]
fn output_of_an_int_costs_one_variable() {
    let mut b = InstructionBuilder::new();
    b.emit_push(7).emit_stow(Register(0));
    b.emit_push(0).emit_output(Register(0));
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_output_slots(4);
    vm.run(&bytecode).expect("vm run");
    assert_eq!(vm.memory_used(), 8);
}

#[test]
fn input_charges_for_the_calldata_it_copies() {
    // A calldata entry the host supplied is duplicated into the register
    // file, and the copy is as real as an allocation the program made itself.
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_input(Register(0));
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_calldata(vec![RegVal::VecInt(vec![0; 64])]);
    vm.run(&bytecode).expect("vm run");
    assert_eq!(
        vm.memory_used(),
        64 * 16,
        "64 vec elements at 16 bytes each"
    );
}

#[test]
fn input_beyond_the_budget_copies_nothing() {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_input(Register(0));
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_calldata(vec![RegVal::VecInt(vec![0; 64])]);
    vm.set_memory_limit(64);
    let err = vm
        .run(&bytecode)
        .expect_err("expected the copy to be rejected");
    assert!(
        matches!(err, Error::MemoryLimitExceeded { .. }),
        "expected MemoryLimitExceeded, got {err:?}"
    );
    assert_eq!(
        vm.memory_used(),
        0,
        "charge-before-allocate: nothing was copied"
    );
}

// ---------------------------------------------------------------------------
// The charge schedule is a set of literals, not a function of pointer width
// ---------------------------------------------------------------------------
//
// The rates are normative and target-independent. Deriving one from
// `size_of::<usize>()` or `size_of::<XqmxModel>()` makes the deployed wasm32
// VM enforce a schedule that the spec, the published documentation and this
// crate's own 64-bit build all disagree with. These tests pin each rate as a
// number, so a derivation reintroduced on any target fails here rather than
// on chain.

#[test]
fn a_variable_costs_eight_bytes() {
    let vm = run(|b| {
        b.emit_push(100).emit_bsmx(Register(0)).emit_halt();
    });
    assert_eq!(vm.memory_used(), 100 * 8);
}

#[test]
fn a_vec_element_costs_sixteen_bytes() {
    let vm = run(|b| {
        b.emit_vec_i(Register(0));
        b.emit_push(1).emit_vec_push(Register(0));
        b.emit_push(2).emit_vec_push(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.memory_used(), 2 * 16);
}

#[test]
fn a_linear_coefficient_costs_thirty_two_bytes() {
    let vm = run(|b| {
        b.emit_push(1).emit_bqmx(Register(0));
        b.emit_push(0).emit_push(5).emit_set_line(Register(0));
        b.emit_halt();
    });
    assert_eq!(
        vm.memory_used(),
        8 + 32,
        "one variable plus one linear entry"
    );
}

#[test]
fn a_quadratic_coefficient_costs_forty_eight_bytes() {
    let vm = run(|b| {
        b.emit_push(2).emit_bqmx(Register(0));
        b.emit_push(0)
            .emit_push(1)
            .emit_push(5)
            .emit_set_quad(Register(0));
        b.emit_halt();
    });
    assert_eq!(
        vm.memory_used(),
        2 * 8 + 48,
        "two variables plus one quadratic entry"
    );
}

#[test]
fn an_iter_over_a_model_vec_charges_what_each_model_holds() {
    // One model copy has one price. `ITER` used to charge a fixed 96-byte
    // header plus entries while `regval_bytes` -- what `OUTPUT` and `INPUT`
    // charge -- billed the declared size at VARIABLE_BYTES plus entries, so
    // the same model cost a different number of bytes depending on which
    // opcode copied it, and the header rate had no counterpart in the spec
    // at all. Both paths now go through `model_bytes`.
    let mut model = xqvm::XqmxModel::new(Domain::Binary, 4);
    model.set_linear(0, 7);

    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_push(1).emit_iter(Register(0));
    b.emit_next();
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_register(0, RegVal::VecXqmx(vec![model]));
    vm.run(&bytecode).expect("vm run");
    assert_eq!(
        vm.memory_used(),
        4 * 8 + 32,
        "four declared variables plus the model's single linear entry"
    );
}

#[test]
fn iterating_a_model_vec_costs_what_outputting_the_same_model_costs() {
    // The equality the previous test's number rests on, asserted directly:
    // whichever opcode performs the copy, the charge is the same.
    let mut model = xqvm::XqmxModel::new(Domain::Binary, 6);
    model.set_linear(0, 7);
    model.set_quad(0, 1, 3);

    let iter_charge = {
        let mut b = InstructionBuilder::new();
        b.emit_push(0).emit_push(1).emit_iter(Register(0));
        b.emit_next();
        b.emit_halt();
        let bytecode = b.build().expect("builder build");
        let mut vm = Vm::new();
        vm.set_register(0, RegVal::VecXqmx(vec![model.clone()]));
        vm.run(&bytecode).expect("vm run");
        vm.memory_used()
    };

    let output_charge = {
        let mut b = InstructionBuilder::new();
        b.emit_push(0).emit_output(Register(0));
        b.emit_halt();
        let bytecode = b.build().expect("builder build");
        let mut vm = Vm::new();
        vm.set_output_slots(1);
        vm.set_register(0, RegVal::Model(model));
        vm.run(&bytecode).expect("vm run");
        vm.memory_used()
    };

    assert_eq!(
        iter_charge, output_charge,
        "ITER and OUTPUT must price one model copy identically"
    );
}

/// Run `ITER r0 / LVAL r1 / NEXT / HALT` over a one-model `vec<xqmx>` in
/// `r0`, under the given allocation and step budgets.
///
/// No bytecode can append a model to a vec, so the vec is injected through
/// `set_register`, the way a host that passes a `vec<xqmx>` would reach it.
fn run_lval_over_one_model(
    model: xqvm::XqmxModel,
    memory_limit: u64,
    step_limit: u64,
) -> (Vm, Result<(), Error>) {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_push(1).emit_iter(Register(0));
    b.emit_l_val(Register(1));
    b.emit_next();
    b.emit_halt();
    let bytecode = b.build().expect("builder build");
    let mut vm = Vm::new();
    vm.set_memory_limit(memory_limit);
    vm.set_step_limit(step_limit);
    vm.set_register(0, RegVal::VecXqmx(vec![model]));
    let result = vm.run(&bytecode);
    (vm, result)
}

/// A six-variable model with one linear and one quadratic entry: its copy
/// costs `6 * 8 + 32 + 48 = 128` bytes.
fn six_variable_model() -> xqvm::XqmxModel {
    let mut model = xqvm::XqmxModel::new(Domain::Binary, 6);
    model.set_linear(0, 7);
    model.set_quad(0, 1, 3);
    model
}

const SIX_VARIABLE_MODEL_BYTES: u64 = 6 * 8 + 32 + 48;

#[test]
fn lval_of_a_model_element_charges_one_model_copy() {
    // `LVAL` clones the current model out of the loop frame into a
    // register. It charged the steps for that clone but not the bytes, so
    // a loop body could make uncharged model copies while `INPUT`, `OUTPUT`
    // and `ITER` all charged the same copy at `model_bytes` (QUI-2545).
    let (vm, result) = run_lval_over_one_model(
        six_variable_model(),
        DEFAULT_MEMORY_LIMIT,
        DEFAULT_STEP_LIMIT,
    );
    result.expect("vm run");
    assert_eq!(
        vm.memory_used(),
        2 * SIX_VARIABLE_MODEL_BYTES,
        "one copy into the loop frame by ITER, one into r1 by LVAL"
    );
}

#[test]
fn lval_is_refused_when_the_budget_cannot_pay_the_model_copy() {
    // One byte below what ITER and LVAL cost together: ITER is admitted,
    // LVAL is refused, and it is refused before it clones, so r1 is never
    // written.
    let (vm, result) = run_lval_over_one_model(
        six_variable_model(),
        2 * SIX_VARIABLE_MODEL_BYTES - 1,
        DEFAULT_STEP_LIMIT,
    );
    let err = result.expect_err("expected the budget to refuse the LVAL copy");
    assert!(
        matches!(err, Error::MemoryLimitExceeded { .. }),
        "expected MemoryLimitExceeded, got {err:?}"
    );
    assert_eq!(vm.memory_used(), SIX_VARIABLE_MODEL_BYTES);
    assert!(
        matches!(vm.register(1), RegVal::Unset),
        "the charge lands before the clone, so r1 stays unset"
    );
}

#[test]
fn lval_charges_bytes_before_steps() {
    // `SPEC.md`'s error precedence: where an opcode pays both charges,
    // bytes come before steps, so an LVAL that can afford neither raises
    // `MemoryLimitExceeded`. The step limit is the cost of the run up to
    // and including LVAL's own dispatch, so LVAL cannot pay its copy steps
    // either.
    let model = six_variable_model();
    let steps_before_lval_copy = {
        let (vm, result) =
            run_lval_over_one_model(model.clone(), SIX_VARIABLE_MODEL_BYTES, DEFAULT_STEP_LIMIT);
        assert!(
            matches!(result, Err(Error::MemoryLimitExceeded { .. })),
            "expected MemoryLimitExceeded, got {result:?}"
        );
        vm.steps()
    };
    let (_, result) =
        run_lval_over_one_model(model, SIX_VARIABLE_MODEL_BYTES, steps_before_lval_copy);
    assert!(
        matches!(result, Err(Error::MemoryLimitExceeded { .. })),
        "bytes are charged before steps, got {result:?}"
    );
}

#[test]
fn lval_of_an_int_element_charges_no_bytes() {
    // Only a model element is copied out of the frame at a byte cost; an
    // int lands in the register the way `LIDX`'s index does.
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_push(2).emit_iter(Register(0));
    b.emit_l_val(Register(1));
    b.emit_next();
    b.emit_halt();
    let bytecode = b.build().expect("builder build");
    let mut vm = Vm::new();
    vm.set_register(0, RegVal::VecInt(vec![4, 5]));
    vm.run(&bytecode).expect("vm run");
    assert_eq!(
        vm.memory_used(),
        2 * 8,
        "only ITER's copy of the two elements, at the variable rate"
    );
}

// ---------------------------------------------------------------------------
// Loop-nesting cap
// ---------------------------------------------------------------------------

#[test]
fn loop_nesting_is_capped_at_8192_frames() {
    // RANGE and ITER each push a frame and only NEXT pops one, so jumping
    // back over a loop header without running its NEXT grows the loop stack
    // without bound. A LoopFrame is not charged against the allocation
    // budget either, so nothing else bounded it: five instructions grew the
    // stack until the host ran out of memory. The cap mirrors the
    // 8192-element value-stack limit.
    let mut b = InstructionBuilder::new();
    let top = b.label();
    b.place(top)
        .expect("place label")
        .emit_push(0)
        .emit_push(2)
        .emit_range()
        .emit_jump(top);
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    let err = vm
        .run(&bytecode)
        .expect_err("expected the loop stack to overflow");
    assert!(
        matches!(err, Error::LoopStackOverflow { .. }),
        "expected LoopStackOverflow, got {err:?}"
    );
}

#[test]
fn eight_thousand_one_hundred_ninety_two_frames_are_allowed() {
    // The cap is exact: the 8192nd frame is admitted and the 8193rd is not.
    let mut b = InstructionBuilder::new();
    for _ in 0..8192 {
        b.emit_push(0).emit_push(2).emit_range();
    }
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.run(&bytecode).expect("8192 frames should be admitted");
}

// ---------------------------------------------------------------------------
// reset() restores initial conditions
// ---------------------------------------------------------------------------

#[test]
fn reset_clears_the_outputs_of_the_previous_run() {
    // reset() cleared the stack, the registers, the loop stack and the two
    // counters, and left outputs, calldata and the slot count standing -- so
    // a reused VM answered with the previous run's outputs, returning [42]
    // where a fresh VM returns [].
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_input(Register(0));
    b.emit_push(0).emit_output(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_calldata(vec![RegVal::Int(42)]).set_output_slots(1);
    vm.run(&bytecode).expect("vm run");
    assert_eq!(vm.outputs(), &[RegVal::Int(42)]);

    vm.reset();
    assert!(vm.outputs().is_empty(), "outputs must not survive a reset");
    assert_eq!(vm.stack(), []);
    assert_eq!(vm.steps(), 0);
    assert_eq!(vm.memory_used(), 0);

    // The calldata is gone too, so the same program now faults on INPUT
    // rather than silently reading the previous run's host input.
    let err = vm
        .run(&bytecode)
        .expect_err("calldata must not survive a reset");
    assert!(
        matches!(err, Error::CallDataIndex { .. }),
        "expected CallDataIndex, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// Guards whose only pin was a conformance vector
// ---------------------------------------------------------------------------
//
// The vector suite (`tests/vector_suite/`) assembles its programs with
// `xqasm`, which the published tarball does not carry, so it runs from the
// workspace only. A guard reachable from bytecode needs a test that travels
// with the crate. Each test below was verified by mutating its guard to a
// no-op: before these tests existed, every per-language suite stayed green
// under that mutation and only a vector went red.

#[test]
fn one_hot_r_without_a_grid_raises() {
    // A model with no grid has no row to constrain. Writing nothing and
    // returning Continue leaves the constraint silently absent from the
    // model, which then solves cleanly and answers wrongly.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(0).emit_push(1).emit_one_hot_r(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::InvalidGridDimensions {
                rows: 0,
                cols: 0,
                ..
            }
        ),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn one_hot_c_without_a_grid_raises() {
    // The column mirror: same guard, same identity, separate handler.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(0).emit_push(1).emit_one_hot_c(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::InvalidGridDimensions {
                rows: 0,
                cols: 0,
                ..
            }
        ),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn resize_rejects_a_non_positive_row_count() {
    // A negative extent is not a grid. The `usize` conversion below the
    // guard rejects it too, so this pins the identity and the reported
    // extents rather than the guard; the zero case below is the one that
    // discriminates.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(-1).emit_push(2).emit_resize(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::InvalidGridDimensions {
                rows: -1,
                cols: 2,
                ..
            }
        ),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn resize_rejects_a_zero_column_count() {
    // Zero converts cleanly, so this is the case the guard alone catches.
    // Accepting it installs `cols == 0`, which every read-only grid opcode
    // then rejects one instruction later with a fault naming the wrong
    // opcode.
    let err = run_err(|b| {
        b.emit_push(4).emit_bqmx(Register(0));
        b.emit_push(2).emit_push(0).emit_resize(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::InvalidGridDimensions {
                rows: 2,
                cols: 0,
                ..
            }
        ),
        "expected InvalidGridDimensions, got {err:?}"
    );
}

#[test]
fn output_beyond_the_reserved_slots_raises() {
    // The slot count is the host's allocation, and `OUTPUT` may not write
    // past it. Without the bound the write silently lands nowhere and the
    // host reads an unset slot for a value the program believes it returned.
    let mut b = InstructionBuilder::new();
    b.emit_push(42).emit_stow(Register(0));
    b.emit_push(3).emit_output(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_output_slots(1);
    let err = vm.run(&bytecode).expect_err("expected error");
    assert!(
        matches!(err, Error::OutputIndex { index: 3, len: 1 }),
        "expected OutputIndex, got {err:?}"
    );
}

#[test]
fn output_to_the_last_reserved_slot_is_accepted() {
    // The bound is exclusive on the count, not on the last index: reserving
    // four slots must leave slot 3 writable.
    let mut b = InstructionBuilder::new();
    b.emit_push(42).emit_stow(Register(0));
    b.emit_push(3).emit_output(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_output_slots(4);
    vm.run(&bytecode).expect("vm run");
    assert_eq!(vm.outputs().get(3), Some(&RegVal::Int(42)));
}

#[test]
fn output_to_a_negative_slot_raises() {
    let mut b = InstructionBuilder::new();
    b.emit_push(42).emit_stow(Register(0));
    b.emit_push(-1).emit_output(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_output_slots(4);
    let err = vm.run(&bytecode).expect_err("expected error");
    assert!(
        matches!(err, Error::OutputIndex { index: -1, len: 4 }),
        "expected OutputIndex, got {err:?}"
    );
}
// ---------------------------------------------------------------------------
// Metering (QUI-1056)
// ---------------------------------------------------------------------------

#[test]
fn instructions_and_steps_agree_when_every_opcode_costs_base() {
    // 100 NOPs and a HALT: nothing here charges beyond the base cost, so the
    // metered count and the dispatch ordinal are the same number.
    let mut b = InstructionBuilder::new();
    for _ in 0..100 {
        b.emit_nop();
    }
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_unlimited_steps();
    vm.run(&bytecode).expect("runs to HALT");
    assert_eq!(vm.steps(), 101);
    assert_eq!(vm.instructions(), 101);
}

#[test]
fn step_limit_error_reports_the_refused_charge() {
    let mut b = InstructionBuilder::new();
    b.emit_push(1).emit_push(2).emit_add();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_step_limit(2);
    let err = vm.run(&bytecode).expect_err("two steps is one too few");
    let Error::StepLimitExceeded {
        requested,
        used,
        limit,
        ..
    } = err
    else {
        panic!("expected StepLimitExceeded, got {err:?}");
    };
    assert_eq!(requested, 1, "the base charge is what was refused");
    assert_eq!(used, 2);
    assert_eq!(limit, 2);
}

#[test]
fn a_grid_scan_charges_for_its_extent() {
    // Two grids of different width, scanned identically. If ROWSUM still
    // cost one step the two runs would cost the same, which is the bug: a
    // register declared with the whole allocation budget can be gridded as
    // a single row, so an uncharged scan buys unbounded work per step.
    fn steps_for(cols: i64) -> u64 {
        let mut b = InstructionBuilder::new();
        b.emit_push(cols).emit_bqmx(Register(0));
        b.emit_push(1).emit_push(cols).emit_resize(Register(0));
        b.emit_push(0).emit_row_sum(Register(0)).emit_halt();
        let bytecode = b.build().expect("builder build");

        let mut vm = Vm::new();
        vm.set_unlimited_steps();
        vm.run(&bytecode).expect("vm run");
        vm.steps()
    }

    let narrow = steps_for(4);
    let wide = steps_for(64);

    // Instruction count is identical between the two runs -- only the
    // declared width differs -- so the whole difference is the scan charge.
    assert_eq!(wide - narrow, 60 * xqvm::metering::GRID_CELL_STEPS);
}

#[test]
fn a_grid_scan_is_refused_before_it_walks_the_grid() {
    // The charge lands before the scan, so a program that cannot pay does
    // no work at all -- the same discipline the allocation budget uses.
    let cols = 4_096i64;
    let mut b = InstructionBuilder::new();
    b.emit_push(cols).emit_bqmx(Register(0));
    b.emit_push(1).emit_push(cols).emit_resize(Register(0));
    b.emit_push(0).emit_row_sum(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    // Enough for every instruction's base cost and nothing like enough for
    // the scan, so the ROWSUM itself is what gets refused.
    let mut vm = Vm::new();
    vm.set_step_limit(64);
    let err = vm.run(&bytecode).expect_err("the scan is unaffordable");
    let Error::StepLimitExceeded {
        requested, limit, ..
    } = err
    else {
        panic!("expected StepLimitExceeded, got {err:?}");
    };
    assert_eq!(
        requested,
        u64::try_from(cols).unwrap() * xqvm::metering::GRID_CELL_STEPS,
        "the refused charge is the whole row, not a partial walk"
    );
    assert_eq!(limit, 64);
}

#[test]
fn a_grid_scan_charges_nothing_extra_for_a_bad_operand() {
    // Validation precedes the charge, so an out-of-range row still faults
    // for its own reason and is billed only the base cost of the dispatch.
    let mut b = InstructionBuilder::new();
    b.emit_push(8).emit_bqmx(Register(0));
    b.emit_push(2).emit_push(4).emit_resize(Register(0));
    b.emit_push(99).emit_row_sum(Register(0)).emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_unlimited_steps();
    let err = vm
        .run(&bytecode)
        .expect_err("row 99 is outside a 2-row grid");
    assert!(
        matches!(err, Error::IndexOutOfBounds { .. }),
        "expected IndexOutOfBounds, got {err:?}"
    );
    // Seven dispatches, none of which charge beyond the base cost: the
    // ROWSUM faulted before its scan charge landed.
    assert_eq!(vm.steps(), 7 * xqvm::metering::BASE_STEPS);
}

#[test]
fn energy_charges_for_the_model_it_evaluates() {
    // Two models of different size, evaluated identically. If ENERGY still
    // cost one step the two runs would cost the same, which is the bug.
    fn steps_for(terms: i64) -> u64 {
        let mut b = InstructionBuilder::new();
        b.emit_push(terms).emit_bqmx(Register(0));
        for i in 0..terms {
            b.emit_push(i).emit_push(1).emit_set_line(Register(0));
        }
        b.emit_push(terms).emit_bsmx(Register(1));
        b.emit_energy(Register(0), Register(1)).emit_halt();
        let bytecode = b.build().expect("builder build");

        let mut vm = Vm::new();
        vm.set_unlimited_steps();
        vm.run(&bytecode).expect("vm run");
        vm.steps()
    }

    let small = steps_for(4);
    let large = steps_for(8);
    assert!(
        large > small,
        "a bigger model must cost more: {large} vs {small}"
    );

    // Exactly the modelled amount: four more setup instructions' worth of
    // coefficient writes, four more sample elements charged when BSMX fills
    // the buffer, four more sample elements to copy during ENERGY's own
    // read, four more terms to accumulate.
    assert_eq!(
        large - small,
        4 * (3 * xqvm::metering::BASE_STEPS + xqvm::metering::COEFF_WRITE_STEPS)
            + 4 * xqvm::metering::SAMPLE_COPY_STEPS
            + 4 * xqvm::metering::SAMPLE_COPY_STEPS
            + 4 * xqvm::metering::MODEL_TERM_STEPS
    );
}

#[test]
fn onehot_charges_for_the_expansion_it_writes() {
    // ONEHOTR writes one linear term per column and one quadratic term per
    // pair of columns, ONEHOTC the same per row. Doubling the line roughly
    // quadruples the work, and the step count has to see it. Each runs on a
    // single-line grid (1 x n for a row, n x 1 for a column), so charging
    // along the wrong axis charges for a line of one and fails here.
    fn steps_for(n: i64, column: bool) -> u64 {
        let mut b = InstructionBuilder::new();
        b.emit_push(n).emit_bqmx(Register(0));
        if column {
            b.emit_push(n).emit_push(1).emit_resize(Register(0));
            b.emit_push(0).emit_push(5).emit_one_hot_c(Register(0));
        } else {
            b.emit_push(1).emit_push(n).emit_resize(Register(0));
            b.emit_push(0).emit_push(5).emit_one_hot_r(Register(0));
        }
        b.emit_halt();
        let bytecode = b.build().expect("builder build");

        let mut vm = Vm::new();
        vm.set_unlimited_steps();
        vm.run(&bytecode).expect("vm run");
        vm.steps()
    }

    use xqvm::metering::equality_expansion_steps;
    for (opcode, column) in [("ONEHOTR", false), ("ONEHOTC", true)] {
        let four = steps_for(4, column);
        let eight = steps_for(8, column);
        assert_eq!(
            eight - four,
            equality_expansion_steps(8) - equality_expansion_steps(4),
            "{opcode}: the whole difference is the expansion: {eight} vs {four}"
        );
    }
}

#[test]
fn a_coefficient_write_costs_more_than_a_nop() {
    // SETLINE inserts into a sparse map. Pricing it at a NOP is what let the
    // flat per-step weight be wrong (QUI-1056).
    let mut b = InstructionBuilder::new();
    b.emit_push(2).emit_bqmx(Register(0));
    b.emit_push(0).emit_push(3).emit_set_line(Register(0));
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_unlimited_steps();
    vm.run(&bytecode).expect("vm run");

    // PUSH, BQMX, PUSH, PUSH, SETLINE, HALT = 6 dispatches.
    assert_eq!(vm.instructions(), 6);
    assert_eq!(
        vm.steps(),
        6 * xqvm::metering::BASE_STEPS + xqvm::metering::COEFF_WRITE_STEPS
    );
}

#[test]
fn allocating_a_sample_costs_its_length() {
    // BSMX fills a buffer of `size`. One step for an arbitrarily long fill is
    // the same unbounded-work-per-step bug as ENERGY (QUI-1056).
    fn steps_for(size: i64) -> u64 {
        let mut b = InstructionBuilder::new();
        b.emit_push(size).emit_bsmx(Register(0)).emit_halt();
        let bytecode = b.build().expect("builder build");

        let mut vm = Vm::new();
        vm.set_unlimited_steps();
        vm.run(&bytecode).expect("vm run");
        vm.steps()
    }

    assert_eq!(
        steps_for(1_000) - steps_for(0),
        1_000 * xqvm::metering::SAMPLE_COPY_STEPS
    );
}

#[test]
fn reading_a_model_out_of_a_register_costs_its_coefficients() {
    // OUTPUT clones the register wholesale, and a register can hold a model.
    fn steps_for(terms: i64) -> u64 {
        let mut b = InstructionBuilder::new();
        b.emit_push(terms.max(1)).emit_bqmx(Register(0));
        for i in 0..terms {
            b.emit_push(i).emit_push(1).emit_set_line(Register(0));
        }
        b.emit_push(0).emit_output(Register(0)).emit_halt();
        let bytecode = b.build().expect("builder build");

        let mut vm = Vm::new();
        vm.set_unlimited_steps();
        vm.set_output_slots(1);
        vm.run(&bytecode).expect("vm run");
        vm.steps()
    }

    let extra_terms = 8;
    let per_term_setup = 3 * xqvm::metering::BASE_STEPS + xqvm::metering::COEFF_WRITE_STEPS;
    assert_eq!(
        steps_for(extra_terms) - steps_for(0),
        u64::try_from(extra_terms).expect("small") * per_term_setup
            // the OUTPUT clone now carries the model's coefficients too
            + u64::try_from(extra_terms).expect("small") * xqvm::metering::COEFF_WRITE_STEPS
    );
}

#[test]
fn skipping_an_empty_loop_charges_for_the_scan() {
    // A RANGE with count <= 0 does not enter its body; the run loop decodes
    // forward to the matching NEXT instead. That scan is O(body length), so
    // every instruction it consumes pays BASE_STEPS -- otherwise an
    // empty-bodied loop in a hot path rents an unmetered walk over the
    // deployed bytecode (QUI-1056).
    fn steps_for(body: usize) -> u64 {
        let mut b = InstructionBuilder::new();
        b.emit_push(0).emit_push(0).emit_range();
        for _ in 0..body {
            b.emit_nop();
        }
        b.emit_next().emit_halt();
        let bytecode = b.build().expect("builder build");

        let mut vm = Vm::new();
        vm.set_unlimited_steps();
        vm.run(&bytecode).expect("vm run");
        vm.steps()
    }

    // Four dispatched instructions (PUSH, PUSH, RANGE, HALT) plus the NEXT
    // the scan consumes, plus one per body instruction.
    assert_eq!(steps_for(0), 5 * xqvm::metering::BASE_STEPS);
    assert_eq!(
        steps_for(64) - steps_for(0),
        64 * xqvm::metering::BASE_STEPS
    );
}

#[test]
fn a_skipped_body_is_metered_but_not_dispatched() {
    // The scan charges steps without dispatching, so `steps()` outruns
    // `instructions()` by exactly the number of instructions it consumed.
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_push(0).emit_range();
    for _ in 0..10 {
        b.emit_nop();
    }
    b.emit_next().emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_unlimited_steps();
    vm.run(&bytecode).expect("vm run");
    assert_eq!(vm.instructions(), 4, "PUSH, PUSH, RANGE, HALT");
    assert_eq!(vm.steps(), 4 + 11, "the ten NOPs and the NEXT are metered");
}

#[test]
fn a_skip_scan_that_cannot_pay_does_not_finish() {
    // The scan charges before it decodes, so a program that cannot pay for
    // the whole scan is refused partway through rather than completing it.
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit_push(0).emit_range();
    for _ in 0..100 {
        b.emit_nop();
    }
    b.emit_next().emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_step_limit(10);
    let err = vm.run(&bytecode).expect_err("the scan outruns the budget");
    assert!(
        matches!(err, Error::StepLimitExceeded { .. }),
        "expected StepLimitExceeded, got {err:?}"
    );
}

#[test]
fn constraint_helpers_pay_for_the_coefficients_they_write() {
    // EXCLUDE writes one quadratic term, IMPLIES a linear and a quadratic,
    // REDUCE three quadratics and a linear. Each is priced at the same
    // COEFF_WRITE_STEPS a bare SETQUAD pays (QUI-1056).
    fn steps_for(emit: impl FnOnce(&mut InstructionBuilder)) -> u64 {
        let mut b = InstructionBuilder::new();
        b.emit_push(8).emit_bqmx(Register(0));
        emit(&mut b);
        b.emit_halt();
        let bytecode = b.build().expect("builder build");

        let mut vm = Vm::new();
        vm.set_unlimited_steps();
        vm.run(&bytecode).expect("vm run");
        vm.steps()
    }

    let baseline = steps_for(|_| {});
    // Three PUSHes plus the constraint opcode's own dispatch.
    let dispatch = 4 * xqvm::metering::BASE_STEPS;
    let coeff = xqvm::metering::COEFF_WRITE_STEPS;

    let exclude = steps_for(|b| {
        b.emit_push(0)
            .emit_push(1)
            .emit_push(5)
            .emit_exclude(Register(0));
    });
    assert_eq!(exclude - baseline, dispatch + coeff);

    let implies = steps_for(|b| {
        b.emit_push(0)
            .emit_push(1)
            .emit_push(5)
            .emit_implies(Register(0));
    });
    assert_eq!(implies - baseline, dispatch + 2 * coeff);

    let reduce = steps_for(|b| {
        b.emit_push(0)
            .emit_push(1)
            .emit_push(5)
            // REDUCE's operand is named `model`, so the builder macro does
            // not generate an `emit_reduce`; encode it directly.
            .emit(Instruction::Reduce { model: Register(0) });
    });
    assert_eq!(reduce - baseline, dispatch + 4 * coeff);
}

// ---------------------------------------------------------------------------
// Sample value domain (QUI-1168)
//
// The conformance vectors compare fault identity only, so the exact payload
// -- which variable, which value, which domain -- is asserted here and
// nowhere else.
// ---------------------------------------------------------------------------

#[test]
fn setline_rejects_out_of_domain_binary_value() {
    let err = run_err(|b| {
        b.emit_push(4).emit_bsmx(Register(0));
        b.emit_push(1).emit_push(2).emit_set_line(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::SampleOutOfDomain {
                index: 1,
                value: 2,
                domain: Domain::Binary,
                ..
            }
        ),
        "expected SampleOutOfDomain, got {err:?}"
    );
}

#[test]
fn setline_rejects_zero_on_a_spin_sample() {
    // 0 is the default for the other two domains and sits inside spin's
    // envelope, so it is the value a shared bounds check would let through.
    let err = run_err(|b| {
        b.emit_push(4).emit_ssmx(Register(0));
        b.emit_push(3).emit_push(0).emit_set_line(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::SampleOutOfDomain {
                index: 3,
                value: 0,
                domain: Domain::Spin,
                ..
            }
        ),
        "expected SampleOutOfDomain, got {err:?}"
    );
}

#[test]
fn setline_rejects_negative_on_a_integer_sample() {
    // Legal under the signed centred reading QUI-1150 replaced.
    let err = run_err(|b| {
        b.emit_push(4).emit_push(3).emit_xsmx(Register(0));
        b.emit_push(0).emit_push(-1).emit_set_line(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::SampleOutOfDomain {
                index: 0,
                value: -1,
                domain: Domain::Integer(3),
                ..
            }
        ),
        "expected SampleOutOfDomain, got {err:?}"
    );
}

#[test]
fn setline_rejects_k_itself_on_a_integer_sample() {
    let err = run_err(|b| {
        b.emit_push(4).emit_push(3).emit_xsmx(Register(0));
        b.emit_push(0).emit_push(3).emit_set_line(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::SampleOutOfDomain {
                value: 3,
                domain: Domain::Integer(3),
                ..
            }
        ),
        "expected SampleOutOfDomain, got {err:?}"
    );
}

#[test]
fn addline_rejects_a_result_outside_the_domain() {
    // The delta is 1, a perfectly good binary value; the sum is not.
    let err = run_err(|b| {
        b.emit_push(4).emit_bsmx(Register(0));
        b.emit_push(1).emit_push(1).emit_set_line(Register(0));
        b.emit_push(1).emit_push(1).emit_add_line(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::SampleOutOfDomain {
                index: 1,
                value: 2,
                domain: Domain::Binary,
                ..
            }
        ),
        "expected SampleOutOfDomain, got {err:?}"
    );
}

#[test]
fn addline_rejects_a_result_outside_a_spin_domain() {
    // -1 + 1 = 0, the spin gap. Both operands are in-domain values.
    let err = run_err(|b| {
        b.emit_push(4).emit_ssmx(Register(0));
        b.emit_push(2).emit_push(1).emit_add_line(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::SampleOutOfDomain {
                index: 2,
                value: 0,
                domain: Domain::Spin,
                ..
            }
        ),
        "expected SampleOutOfDomain, got {err:?}"
    );
}

#[test]
fn addline_accepts_a_result_that_returns_to_the_domain() {
    // -1 is not a binary value, but 1 + -1 is. The check is on the result.
    let vm = run(|b| {
        b.emit_push(4).emit_bsmx(Register(0));
        b.emit_push(1).emit_push(1).emit_set_line(Register(0));
        b.emit_push(1).emit_push(-1).emit_add_line(Register(0));
        b.emit_push(1).emit_get_line(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[0]);
}

#[test]
fn setline_leaves_the_sample_unchanged_on_rejection() {
    // The write is rejected before it lands, so the slot keeps its default
    // rather than being partially updated.
    let mut b = InstructionBuilder::new();
    b.emit_push(4).emit_bsmx(Register(0));
    b.emit_push(1).emit_push(2).emit_set_line(Register(0));
    b.emit_halt();
    let bytecode = b.build().expect("builder build");

    let mut vm = Vm::new();
    let _ = vm.run(&bytecode).expect_err("expected error");

    if let RegVal::Sample(s) = vm.register(0) {
        assert_eq!(s.values, vec![0, 0, 0, 0]);
    } else {
        panic!("expected sample register");
    }
}

#[test]
fn model_setline_accepts_any_i64() {
    // A bias is not an assignment. A binary model routinely carries values
    // no binary variable could take.
    let vm = run(|b| {
        b.emit_push(2).emit_bqmx(Register(0));
        b.emit_push(0)
            .emit_push(i64::MIN)
            .emit_set_line(Register(0));
        b.emit_push(1)
            .emit_push(i64::MAX)
            .emit_set_line(Register(0));
        b.emit_push(0).emit_get_line(Register(0));
        b.emit_push(1).emit_get_line(Register(0));
        b.emit_halt();
    });
    assert_eq!(vm.stack(), &[i64::MIN, i64::MAX]);
}

#[test]
fn setline_index_is_checked_before_the_value() {
    // Both faults are available; a write that addresses no variable has no
    // domain to be measured against.
    let err = run_err(|b| {
        b.emit_push(4).emit_bsmx(Register(0));
        b.emit_push(10).emit_push(5).emit_set_line(Register(0));
        b.emit_halt();
    });
    assert!(
        matches!(err, Error::IndexOutOfBounds { index: 10, .. }),
        "expected IndexOutOfBounds, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// Constraint opcodes on non-binary models (QUI-2357)
//
// The conformance vectors compare fault identity only, so the payload -- which
// register, which domain -- is asserted here.
// ---------------------------------------------------------------------------

#[test]
fn exclude_reports_an_integer_k2_model() {
    // k = 2 has values {0, 1}, but the check follows the declared domain.
    // A non-zero slot catches a `reg` that is not the model register's.
    let err = run_err(|b| {
        b.emit_push(4).emit_push(2).emit_xqmx(Register(3));
        b.emit_push(0)
            .emit_push(1)
            .emit_push(5)
            .emit_exclude(Register(3));
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::NonBinaryModel {
                reg: 3,
                domain: Domain::Integer(2),
                ..
            }
        ),
        "expected NonBinaryModel, got {err:?}"
    );
}

#[test]
fn atleastw_reports_the_model_register_not_an_operand() {
    // The model sits in the highest of the three slots, so a payload taken
    // from `indices` (r0) or `coeffs` (r1) would not match.
    let err = run_err(|b| {
        b.emit_push(4).emit_sqmx(Register(2));
        b.emit_vec_i(Register(0));
        b.emit_push(0).emit_vec_push(Register(0));
        b.emit_push(1).emit_vec_push(Register(0));
        b.emit_vec_i(Register(1));
        b.emit_push(2).emit_vec_push(Register(1));
        b.emit_push(3).emit_vec_push(Register(1));
        b.emit_push(2).emit_push(1).emit(Instruction::AtLeastW {
            model: Register(2),
            indices: Register(0),
            coeffs: Register(1),
        });
        b.emit_halt();
    });
    assert!(
        matches!(
            err,
            Error::NonBinaryModel {
                reg: 2,
                domain: Domain::Spin,
                ..
            }
        ),
        "expected NonBinaryModel, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// EQUALITY / ATLEAST / ATLEASTW operand registers
//
// The three read their `indices` and `coeffs` registers in place, beside the
// model register they write. These pin what a program can observe of that:
// which register a type fault names when one register is named twice, that
// the operand registers are left as they were, and that the result does not
// depend on where in the register file the three sit.
// ---------------------------------------------------------------------------

/// Emit a `vec<int>` holding `values` into `reg`.
fn emit_vec_int(b: &mut InstructionBuilder, reg: Register, values: &[i64]) {
    b.emit_vec_i(reg);
    for &v in values {
        b.emit_push(v).emit_vec_push(reg);
    }
}

fn equality_family(model: Register, indices: Register, coeffs: Register) -> [Instruction; 3] {
    [
        Instruction::Equality {
            model,
            indices,
            coeffs,
        },
        Instruction::AtLeast { model, indices },
        Instruction::AtLeastW {
            model,
            indices,
            coeffs,
        },
    ]
}

#[test]
fn equality_family_rejects_a_model_named_as_its_indices_register() {
    // r0 holds a model and is named as both `model` and `indices`. The
    // operand vecs are read before the model register is discriminated, so
    // the fault is r0 failing as a `vec<int>`.
    let (shared, other) = (Register(0), Register(1));
    for instr in equality_family(shared, shared, other) {
        let err = run_err(|b| {
            b.emit_push(4).emit_bqmx(shared);
            emit_vec_int(b, other, &[1, 1]);
            b.emit_push(1).emit_push(1).emit(instr).emit_halt();
        });
        assert!(
            matches!(
                err,
                Error::RegisterType {
                    reg: 0,
                    expected: "vec<int>",
                    got: "model"
                }
            ),
            "{}: got {err:?}",
            instr.mnemonic()
        );
    }
}

#[test]
fn equality_family_rejects_a_model_named_as_its_coeffs_register() {
    let (shared, other) = (Register(0), Register(1));
    for instr in [
        Instruction::Equality {
            model: shared,
            indices: other,
            coeffs: shared,
        },
        Instruction::AtLeastW {
            model: shared,
            indices: other,
            coeffs: shared,
        },
    ] {
        let err = run_err(|b| {
            b.emit_push(4).emit_bqmx(shared);
            emit_vec_int(b, other, &[0, 1]);
            b.emit_push(1).emit_push(1).emit(instr).emit_halt();
        });
        assert!(
            matches!(
                err,
                Error::RegisterType {
                    reg: 0,
                    expected: "vec<int>",
                    got: "model"
                }
            ),
            "{}: got {err:?}",
            instr.mnemonic()
        );
    }
}

#[test]
fn equality_family_rejects_a_vec_named_as_its_model_register() {
    // The other way round: r0 holds a `vec<int>` and is named as `model` and
    // as an operand. It passes as an operand, the charge is paid, and it then
    // fails as a model.
    let (shared, other) = (Register(0), Register(1));
    let instrs = equality_family(shared, shared, other).into_iter().chain([
        Instruction::Equality {
            model: shared,
            indices: other,
            coeffs: shared,
        },
        Instruction::AtLeastW {
            model: shared,
            indices: other,
            coeffs: shared,
        },
    ]);
    for instr in instrs {
        let err = run_err(|b| {
            emit_vec_int(b, shared, &[0, 1]);
            emit_vec_int(b, other, &[0, 1]);
            b.emit_push(1).emit_push(1).emit(instr).emit_halt();
        });
        assert!(
            matches!(
                err,
                Error::RegisterType {
                    reg: 0,
                    expected: "model",
                    got: "vec<int>"
                }
            ),
            "{}: got {err:?}",
            instr.mnemonic()
        );
    }
}

#[test]
fn equality_family_reports_an_unset_operand_as_a_register_type_error() {
    // An unset operand register is a type fault naming that register, not
    // the `UnsetRegister` fault other `vec<int>` readers raise.
    let (model, indices, coeffs) = (Register(0), Register(1), Register(2));
    for instr in equality_family(model, indices, coeffs) {
        let err = run_err(|b| {
            b.emit_push(4).emit_bqmx(model);
            emit_vec_int(b, coeffs, &[1, 1]);
            b.emit_push(1).emit_push(1).emit(instr).emit_halt();
        });
        assert!(
            matches!(
                err,
                Error::RegisterType {
                    reg: 1,
                    expected: "vec<int>",
                    got: "unset"
                }
            ),
            "{} with unset indices: got {err:?}",
            instr.mnemonic()
        );
    }
    for instr in [
        Instruction::Equality {
            model,
            indices,
            coeffs,
        },
        Instruction::AtLeastW {
            model,
            indices,
            coeffs,
        },
    ] {
        let err = run_err(|b| {
            b.emit_push(4).emit_bqmx(model);
            emit_vec_int(b, indices, &[0, 1]);
            b.emit_push(1).emit_push(1).emit(instr).emit_halt();
        });
        assert!(
            matches!(
                err,
                Error::RegisterType {
                    reg: 2,
                    expected: "vec<int>",
                    got: "unset"
                }
            ),
            "{} with unset coeffs: got {err:?}",
            instr.mnemonic()
        );
    }
}

#[test]
fn equality_and_atleastw_accept_one_register_as_indices_and_coeffs() {
    // Naming one register twice reads it twice: the result is the one two
    // registers holding the same vec give.
    let values = [0, 2, 3];
    let (model, first, second) = (Register(0), Register(1), Register(2));
    let build = |indices: Register, coeffs: Register, weighted: bool| {
        run(|b| {
            b.emit_push(4).emit_bqmx(model);
            emit_vec_int(b, first, &values);
            emit_vec_int(b, second, &values);
            b.emit_push(2).emit_push(3);
            b.emit(if weighted {
                Instruction::AtLeastW {
                    model,
                    indices,
                    coeffs,
                }
            } else {
                Instruction::Equality {
                    model,
                    indices,
                    coeffs,
                }
            });
            b.emit_halt();
        })
    };
    for weighted in [false, true] {
        let shared = build(first, first, weighted);
        let separate = build(first, second, weighted);
        assert!(matches!(shared.register(0), RegVal::Model(_)));
        assert_eq!(
            shared.register(0),
            separate.register(0),
            "weighted={weighted}"
        );
        assert_eq!(shared.steps(), separate.steps(), "weighted={weighted}");
        assert_eq!(
            shared.memory_used(),
            separate.memory_used(),
            "weighted={weighted}"
        );
    }
}

#[test]
fn equality_family_leaves_its_operand_registers_as_they_were() {
    let (model, indices, coeffs) = (Register(0), Register(1), Register(2));
    let idx = [0, 1, 3];
    let weights = [2, 1, 4];
    let unchanged = |vm: &Vm, what: &str| {
        assert_eq!(vm.register(1), &RegVal::VecInt(idx.to_vec()), "{what}");
        assert_eq!(vm.register(2), &RegVal::VecInt(weights.to_vec()), "{what}");
    };
    for instr in equality_family(model, indices, coeffs) {
        let program = |b: &mut InstructionBuilder, size: i64| {
            b.emit_push(size).emit_bqmx(model);
            emit_vec_int(b, indices, &idx);
            emit_vec_int(b, coeffs, &weights);
            b.emit_push(1).emit_push(1).emit(instr).emit_halt();
        };

        // A completed expansion.
        let (vm, result) = run_with_memory_limit(1 << 30, |b| program(b, 4));
        result.expect("vm run");
        unchanged(&vm, instr.mnemonic());

        // A charge the budget cannot pay: 128 bytes cover the model and the
        // six VECPUSHes and not the expansion.
        let (vm, result) = run_with_memory_limit(128, |b| program(b, 4));
        assert!(
            matches!(result, Err(Error::MemoryLimitExceeded { .. })),
            "{}: got {result:?}",
            instr.mnemonic()
        );
        unchanged(&vm, instr.mnemonic());
    }

    // A fault after the charge and the model borrow: index 3 is outside a
    // three-variable model. EQUALITY would grow the model to hold it, so
    // only the other two are run.
    for instr in [
        Instruction::AtLeast { model, indices },
        Instruction::AtLeastW {
            model,
            indices,
            coeffs,
        },
    ] {
        let (vm, result) = run_with_memory_limit(1 << 30, |b| {
            b.emit_push(3).emit_bqmx(model);
            emit_vec_int(b, indices, &idx);
            emit_vec_int(b, coeffs, &weights);
            b.emit_push(1).emit_push(1).emit(instr).emit_halt();
        });
        assert!(
            matches!(result, Err(Error::IndexOutOfBounds { index: 3, .. })),
            "{}: got {result:?}",
            instr.mnemonic()
        );
        unchanged(&vm, instr.mnemonic());
    }
}

#[test]
fn equality_family_does_not_depend_on_where_its_registers_sit() {
    // The model at the bottom of the register file, at the top, and between
    // its two operands.
    let placements = [
        (Register(0), Register(254), Register(255)),
        (Register(255), Register(0), Register(1)),
        (Register(1), Register(0), Register(2)),
        (Register(1), Register(2), Register(0)),
    ];
    for kind in 0..3usize {
        let models: Vec<RegVal> = placements
            .iter()
            .map(|&(model, indices, coeffs)| {
                let instr = equality_family(model, indices, coeffs)
                    .into_iter()
                    .nth(kind)
                    .expect("three opcodes");
                let vm = run(|b| {
                    b.emit_push(4).emit_bqmx(model);
                    emit_vec_int(b, indices, &[0, 1, 3]);
                    emit_vec_int(b, coeffs, &[2, 1, 4]);
                    b.emit_push(1).emit_push(5).emit(instr).emit_halt();
                });
                vm.register(model.slot()).clone()
            })
            .collect();
        let first = models.first().expect("four placements");
        assert!(matches!(first, RegVal::Model(_)));
        for other in &models {
            assert_eq!(first, other, "opcode {kind}");
        }
    }
}

#[test]
fn atleast_is_atleastw_with_unit_weights() {
    // ATLEAST applies the unit weight without building a vec of ones; the
    // model it leaves is the one ATLEASTW leaves when handed that vec.
    // `k = 1` of three needs two slack variables and `k = 3` needs none.
    let (model, indices, coeffs) = (Register(0), Register(1), Register(2));
    for k in [1, 2, 3] {
        let build = |instr: Instruction| {
            run(|b| {
                b.emit_push(4).emit_bqmx(model);
                emit_vec_int(b, indices, &[0, 2, 3]);
                emit_vec_int(b, coeffs, &[1, 1, 1]);
                b.emit_push(k).emit_push(7).emit(instr).emit_halt();
            })
        };
        let unit = build(Instruction::AtLeast { model, indices });
        let weighted = build(Instruction::AtLeastW {
            model,
            indices,
            coeffs,
        });
        assert_eq!(unit.register(0), weighted.register(0), "k={k}");
        assert_eq!(unit.steps(), weighted.steps(), "k={k}");
        assert_eq!(unit.memory_used(), weighted.memory_used(), "k={k}");
    }
}
