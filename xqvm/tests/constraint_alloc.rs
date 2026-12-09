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

//! `EQUALITY`, `ATLEAST` and `ATLEASTW` read their operand vecs in place.
//!
//! A copy of an `indices` or `coeffs` register is heap the memory budget
//! never sees, and so is a vector of unit or combined coefficients built for
//! the expansion. No conformance vector can observe heap use, so this target
//! measures it: a global allocator tracks the live bytes the current thread
//! holds, and each test reads the high-water mark of one run.
//!
//! Two runs per opcode, both ending in a fault so that the model's own
//! coefficient storage never enters the measurement:
//!
//! - the expansion charge is refused, which happens before the handler has
//!   any reason to allocate, so the run may hold nothing that scales with the
//!   operands;
//! - the first coefficient written overflows, which happens after everything
//!   the handler builds for the expansion exists, so the run may hold the
//!   converted index vector (one `usize` per index) and nothing else of that
//!   size.
//!
//! Its own target, because the counting allocator is process-wide.

#![expect(
    unsafe_code,
    reason = "test - a GlobalAlloc impl forwards to System and is unsafe by signature"
)]
#![expect(
    unused_results,
    clippy::expect_used,
    reason = "test helpers - builder results and panics on failure are intentional"
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use xqvm::bytecode::{InstructionBuilder, Register};
use xqvm::{Error, Instruction, RegVal, Vm};

/// Forwards to `System` and tracks the bytes the current thread has live,
/// with their high-water mark. Thread-local so the test harness's own threads
/// and the other tests in this target do not count.
struct Counting;

thread_local! {
    static LIVE: Cell<u64> = const { Cell::new(0) };
    static PEAK: Cell<u64> = const { Cell::new(0) };
}

fn widen(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

fn grow(bytes: usize) {
    // `try_with`: allocations during thread teardown find the slot gone.
    let _ = LIVE.try_with(|live| {
        let now = live.get().saturating_add(widen(bytes));
        live.set(now);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(now)));
    });
}

fn shrink(bytes: usize) {
    // Saturating: memory allocated before a measurement began may be freed
    // during it.
    let _ = LIVE.try_with(|live| live.set(live.get().saturating_sub(widen(bytes))));
}

// SAFETY: every method forwards to `System` with the caller's arguments.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        shrink(layout.size());
        // SAFETY: the caller upholds `GlobalAlloc::dealloc`'s contract.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        shrink(layout.size());
        grow(new_size);
        // SAFETY: the caller upholds `GlobalAlloc::realloc`'s contract.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Elements in each operand vec. A power of two, so a vector grown to hold
/// exactly this many elements has no spare capacity whatever its growth
/// policy, and large enough that one copy dwarfs every fixed-size allocation
/// a run makes.
const N: usize = 1 << 18;

/// Bytes one copy of an operand vec costs.
const VEC_BYTES: u64 = 8 * (1 << 18);

const MODEL: Register = Register(0);
const INDICES: Register = Register(1);
const COEFFS: Register = Register(2);

fn family() -> [Instruction; 3] {
    [
        Instruction::Equality {
            model: MODEL,
            indices: INDICES,
            coeffs: COEFFS,
        },
        Instruction::AtLeast {
            model: MODEL,
            indices: INDICES,
        },
        Instruction::AtLeastW {
            model: MODEL,
            indices: INDICES,
            coeffs: COEFFS,
        },
    ]
}

/// Run `BQMX r0` of four variables and then `instr` with `target` (or `k`)
/// and `penalty` on the stack, over `N` indices of zero and `N` unit weights
/// loaded into the registers beforehand. Returns the fault and the high-water
/// mark of the bytes the run held.
fn peak_of_faulting_run(
    instr: Instruction,
    target: i64,
    penalty: i64,
    memory_limit: u64,
) -> (Error, u64) {
    let mut b = InstructionBuilder::new();
    b.emit_push(4).emit_bqmx(MODEL);
    b.emit_push(target)
        .emit_push(penalty)
        .emit(instr)
        .emit_halt();
    let program = b.build().expect("builder build");

    let mut vm = Vm::new();
    vm.set_memory_limit(memory_limit).set_unlimited_steps();
    vm.set_register(INDICES.slot(), RegVal::VecInt(vec![0; N]));
    vm.set_register(COEFFS.slot(), RegVal::VecInt(vec![1; N]));

    LIVE.with(|live| live.set(0));
    PEAK.with(|peak| peak.set(0));
    let err = vm.run(&program).expect_err("the run is built to fault");
    let peak = PEAK.with(Cell::get);

    assert_eq!(
        vm.register(INDICES.slot()),
        &RegVal::VecInt(vec![0; N]),
        "{}: the indices register must survive the fault",
        instr.mnemonic()
    );
    assert_eq!(
        vm.register(COEFFS.slot()),
        &RegVal::VecInt(vec![1; N]),
        "{}: the coeffs register must survive the fault",
        instr.mnemonic()
    );
    (err, peak)
}

#[test]
fn a_refused_charge_holds_nothing_the_size_of_an_operand() {
    // 1 KiB pays for the four-variable model and not for an expansion over
    // `N` terms, so each opcode faults at its charge.
    for instr in family() {
        let (err, peak) = peak_of_faulting_run(instr, 1, 1, 1 << 10);
        assert!(
            matches!(err, Error::MemoryLimitExceeded { .. }),
            "{}: expected MemoryLimitExceeded, got {err:?}",
            instr.mnemonic()
        );
        assert!(
            peak < VEC_BYTES / 16,
            "{}: held {peak} bytes before a refused charge; one operand copy is {VEC_BYTES}",
            instr.mnemonic()
        );
    }
}

#[test]
fn an_expansion_holds_only_the_converted_indices() {
    // With `target` (or `k`) 2 and unit weights, the first linear
    // coefficient is `penalty * (1 * (1 - 4))`, which overflows at
    // `penalty = i64::MAX` before any term is written. By then the handler
    // has built everything it builds for the expansion.
    let index_bytes = widen(N.saturating_mul(size_of::<usize>()));
    for instr in family() {
        let (err, peak) = peak_of_faulting_run(instr, 2, i64::MAX, u64::MAX);
        assert!(
            matches!(err, Error::ArithmeticOverflow { .. }),
            "{}: expected ArithmeticOverflow, got {err:?}",
            instr.mnemonic()
        );
        // The converted indices, plus half an operand copy of headroom: a
        // second vector of `N` elements does not fit.
        assert!(
            peak < index_bytes.saturating_add(VEC_BYTES / 2),
            "{}: held {peak} bytes for the expansion; the converted indices are {index_bytes} and one operand copy is {VEC_BYTES}",
            instr.mnemonic()
        );
    }
}
