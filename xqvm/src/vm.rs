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

//! XQVM bytecode interpreter.
//!
//! [`Vm`] executes XQVM bytecode programs. It maintains an integer stack,
//! a 256-slot register file, a loop stack, and optional calldata / output slots.
//! Constants are encoded inline in `PUSH1`..`PUSH8` instructions; no
//! separate constant pool is required.
//!
//! # Examples
//!
//! ```rust
//! use xqvm::Vm;
//! use xqvm::InstructionBuilder;
//!
//! // Build: PUSH 3 + PUSH 4 = 7; HALT.
//! let mut b = InstructionBuilder::new();
//! b.emit_push(3).emit_push(4).emit_add().emit_halt();
//! let program = b.build().unwrap();
//!
//! let mut vm = Vm::new();
//! vm.run(&program).unwrap();
//! assert_eq!(vm.stack(), &[7]);
//! ```

#[cfg(not(feature = "std"))]
use alloc::{format, vec, vec::Vec};

use crate::bytecode::{Cursor, Instruction, Program, Register};
use crate::opcodes;

use crate::error::Error;
use crate::metering;
use crate::metering::{
    COEFF_WRITE_STEPS, ELEMENT_COPY_STEPS, GRID_CELL_STEPS, SAMPLE_COPY_STEPS,
    equality_expansion_steps, model_eval_steps, value_copy_steps, widen,
};
use crate::model::{Domain, ModelFault, XqmxModel, XqmxSample, grid_fits};
use crate::tracer::{NoopTracer, StepState, Tracer};
use crate::value::{RegVal, XqmxGridRefMut};

// ---------------------------------------------------------------------------
// Loop support
// ---------------------------------------------------------------------------

/// The kind of the active loop.
#[derive(Debug)]
pub(crate) enum LoopKind {
    /// A range loop started by `RANGE`. Iterates current..end.
    Range { current: i64, end: i64 },
    /// A vec-iteration loop started by `ITER`. The frame owns a copy of the
    /// slice `vec[start_offset..start_offset + elements.len()]` taken at the
    /// time `ITER` ran, so subsequent mutations to the source register do
    /// not affect the iteration. `start_offset` is reported by `LIDX` so
    /// loop bodies can recover the original vec position.
    Iter {
        elements: IterElements,
        start_offset: usize,
        index: usize,
    },
}

/// Storage for the slice copied by `ITER`.
///
/// Vecs hold either `Int` or `Model` elements, so the loop frame
/// carries one of two parallel buffers rather than a `Vec<RegVal>` (which
/// would force `RegVal::default()` placeholders into every slot).
#[derive(Debug)]
pub(crate) enum IterElements {
    Int(Vec<i64>),
    Xqmx(Vec<XqmxModel>),
}

impl IterElements {
    fn len(&self) -> usize {
        match self {
            Self::Int(v) => v.len(),
            Self::Xqmx(v) => v.len(),
        }
    }
}

/// A single frame on the loop stack.
#[derive(Debug)]
pub(crate) struct LoopFrame {
    /// The kind of loop.
    pub kind: LoopKind,
    /// Byte offset of the first instruction inside the loop body
    /// (the instruction immediately after `RANGE` or `ITER`).
    pub body_start: usize,
}

// ---------------------------------------------------------------------------
// Step result
// ---------------------------------------------------------------------------

/// Control-flow signal returned by each instruction handler.
#[derive(Debug)]
pub(crate) enum StepResult {
    /// Advance to the next sequential instruction.
    Continue,
    /// Jump to the basic block identified by this label index.
    Jump(u16),
    /// Seek the instruction stream to the given byte offset (loop back-edge).
    Seek(usize),
    /// Stop execution.
    Halt,
    /// Push a new loop frame; the run loop sets `body_start` to `cursor.pos()`.
    StartLoop { kind: LoopKind },
    /// Skip the loop body: scan forward to the matching NEXT without pushing a frame.
    SkipLoop,
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Validate `start`/`end` against `len` and return `(start_usize, range)`.
///
/// `ITER` accepts the indices via the value stack as `i64`. The accepted
/// range is `0 <= start <= end` and `0 <= end <= len`; anything outside
/// produces an `IndexOutOfBounds` error pointing at the offending value.
/// `start == end` is permitted and produces an empty range.
fn resolve_iter_slice(
    pos: usize,
    start: i64,
    end: i64,
    len: usize,
) -> Result<(usize, core::ops::Range<usize>), Error> {
    let start_us = usize::try_from(start).map_err(|_| Error::IndexOutOfBounds {
        pos,
        index: start,
        len,
    })?;
    let end_us = usize::try_from(end).map_err(|_| Error::IndexOutOfBounds {
        pos,
        index: end,
        len,
    })?;
    if start_us > len {
        return Err(Error::IndexOutOfBounds {
            pos,
            index: start,
            len,
        });
    }
    if end_us > len {
        return Err(Error::IndexOutOfBounds {
            pos,
            index: end,
            len,
        });
    }
    if start_us > end_us {
        return Err(Error::IndexOutOfBounds {
            pos,
            index: end,
            len,
        });
    }
    Ok((start_us, start_us..end_us))
}

/// Refuse a constraint opcode on a model whose domain is not binary.
///
/// Every constraint expansion in `spec/xqvm/HLF.md` is derived under
/// `x^2 = x`, which fails on a spin model and on an integer model with
/// `k > 2`: there the same coefficients encode a different penalty and the
/// model solves cleanly to a wrong answer. The check is on the declared
/// domain, so an integer model with `k = 2` is refused too (use `BQMX`).
/// Called right after the handler's register type check and before any index
/// or operand check against the model, so a program that faults on an earlier
/// check keeps that fault (`spec/xqvm/SPEC.md`, Error precedence).
fn require_binary(pos: usize, reg: Register, m: &XqmxModel) -> Result<(), Error> {
    match m.domain {
        Domain::Binary => Ok(()),
        domain => Err(Error::NonBinaryModel {
            pos,
            reg: reg.slot(),
            domain,
        }),
    }
}

/// Convert a stack-supplied index to `usize` and bound it against `len`.
///
/// Every opcode that addresses one variable of an `xqmx` takes the index off
/// the value stack as an `i64`, so both ends of the range have to be tested:
/// the conversion rejects a negative index and the comparison rejects one at
/// or past the register's declared variable count. Both report the raw `i64`
/// the program supplied rather than the converted value, so the diagnostic
/// names the operand rather than its narrowing.
///
/// The bound is the declared size, not the capacity of any backing store. A
/// model holds its coefficients sparsely, so an unbounded write would land in
/// the map and grow the model past the count its allocator declared: the
/// program then carries a constraint over variables that do not exist, and
/// still solves cleanly.
fn bounded_index(pos: usize, raw: i64, len: usize) -> Result<usize, Error> {
    let idx = usize::try_from(raw).map_err(|_| Error::IndexOutOfBounds {
        pos,
        index: raw,
        len,
    })?;
    if idx >= len {
        return Err(Error::IndexOutOfBounds {
            pos,
            index: raw,
            len,
        });
    }
    Ok(idx)
}

/// Reject a write whose value falls outside the grid's declared domain.
///
/// A free function rather than a method on [`Vm`] because the caller already
/// holds the `&mut self` borrow through `grid`, so a method would not be
/// callable. Models return `None` from `write_domain` and are always
/// accepted: their coefficients are unbounded `i64` by design.
///
/// # Errors
///
/// Returns [`Error::SampleOutOfDomain`] when `grid` is a sample and `value`
/// is not a member of its domain.
fn check_write_domain(
    pos: usize,
    grid: &XqmxGridRefMut<'_>,
    index: usize,
    value: i64,
) -> Result<(), Error> {
    match grid.write_domain() {
        Some(d) if !d.contains(value) => Err(Error::SampleOutOfDomain {
            pos,
            index,
            value,
            domain: *d,
        }),
        _ => Ok(()),
    }
}

/// Sign-extend a big-endian byte slice (1..=8 bytes) to `i64`.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "`n` is `bytes.len().min(8)`, so `n * 8` is at most 64 and the shift stays in 0..=56"
)]
fn sign_extend_be(bytes: &[u8]) -> i64 {
    debug_assert!(!bytes.is_empty() && bytes.len() <= 8);
    let mut v = 0i64;
    for &b in bytes {
        v = (v << 8) | i64::from(b);
    }
    // bytes.len() is 1..=8 per invariant; try_from never fails for these values,
    // unwrap_or(8) is a no-panic fallback for any impossible length > u32::MAX.
    let n = u32::try_from(bytes.len().min(8)).unwrap_or(8);
    let shift = 64u32 - n * 8;
    (v << shift) >> shift
}

/// Bit length of a positive `i64`: the number of bits needed to write it in
/// binary, at most 63. Callers check `value > 0` first; a negative value
/// would report 64.
#[expect(
    clippy::manual_bit_width,
    reason = "`u64::bit_width` is stable only from Rust 1.99, and xqffi is built from source by pip on macOS and Windows (README.md), so the VM keeps to APIs a pre-1.99 toolchain has"
)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "`leading_zeros()` returns at most `i64::BITS`, so the subtraction stays in 0..=64"
)]
const fn bit_length(value: i64) -> u32 {
    i64::BITS - value.leading_zeros()
}

// ---------------------------------------------------------------------------
// VM struct
// ---------------------------------------------------------------------------

/// Default step limit to guard against infinite loops.
///
/// Public because it is the number every host that does not choose its own
/// has to agree on, and there are four such hosts: `xquad vm run`'s
/// `--step-limit` default, `xquad.vm.VM`, the specification vectors'
/// per-vector default, and this crate. Each used to restate the
/// literal with a comment claiming to match this constant, and nothing
/// enforced the claim.
pub const DEFAULT_STEP_LIMIT: u64 = 10_000_000;

/// Default allocation budget, in bytes.
///
/// Generous for off-chain use (a 1 GiB budget holds a sample of 134 million
/// variables, far beyond anything the toolchain compiles today) while still
/// bounding what a hostile program can ask a host for. Embedders that run
/// untrusted bytecode -- the Substrate pallet above all -- should set a much
/// smaller budget with [`Vm::set_memory_limit`].
///
/// Public for the same reason [`DEFAULT_STEP_LIMIT`] is: `xquad vm run`, the
/// bindings and the vector runner all carry this budget's default, and each
/// restating the literal is how two halves of a limit drift apart.
pub const DEFAULT_MEMORY_LIMIT: u64 = 1 << 30;

/// Largest `size` an allocator may be given.
///
/// The six XQMX allocators take their size straight off the value stack, so
/// the operand is an `i64` and most of its range is not an allocation any
/// target could serve. This is the bound that makes "not an allocation" mean
/// the same thing everywhere: `2^32 - 1` is the largest value a 32-bit
/// `usize` can hold -- not the memory such a target can address, which
/// `2^32 - 1` *variables* is well past at 32 GiB of charge -- so a size
/// within it narrows to `usize` on every target the toolchain supports and a
/// size past it is refused on every target alike.
///
/// The rate constants below explain why a charge may not be derived from the
/// executing target's pointer width. This limit is the same rule applied to
/// the operand rather than to a rate: spelled as `u32::MAX` it is a fixed
/// number that happens to coincide with a 32-bit address space, not a
/// measurement of the host the VM is running on. Deriving it from
/// `usize::MAX` would make a five-billion-variable request an
/// `InvalidAllocation` on a chain node and a successful allocation on the
/// 64-bit machine beside it, which is the divergence this closes.
///
/// It is public for the embedder and because `spec/xqvm` states it
/// normatively: as with [`DEFAULT_MEMORY_LIMIT`], each restating of the
/// literal is how the halves of a limit drift apart.
pub const MAX_ALLOCATION_SIZE: i64 = u32::MAX as i64;

/// Bytes charged per XQMX variable.
///
/// A variable costs one `i64` in a sample's value buffer. Model allocators are
/// charged at the same rate even though [`XqmxModel`] stores its coefficients
/// sparsely: the declared size is a promise that every consumer of the model --
/// `ENERGY`, the sample the program must allocate to evaluate it, every solver
/// backend -- has to materialise, so leaving it uncharged would let a program
/// hand the host an unbounded obligation for free.
const VARIABLE_BYTES: u64 = size_of::<i64>() as u64;

/// Bytes charged per element appended to a `vec<int>`.
///
/// A `Vec` grown one element at a time doubles its capacity, so it holds
/// between one and two elements' worth of buffer per live element. As with the
/// coefficient maps the budget charges the upper end.
const VEC_ELEMENT_BYTES: u64 = 2 * size_of::<i64>() as u64;

/// Bytes charged per nonzero linear coefficient.
///
/// A `BTreeMap` node holds up to eleven key/value pairs behind a fixed header
/// and is typically between half and completely full, so an entry's live cost
/// lies between one and two times its key/value payload. The budget charges the
/// upper end: the accounted total is meant to bound real heap use, not
/// approximate it from below.
///
/// The rate is a literal, not `2 * (size_of::<usize>() + size_of::<i64>())`.
/// The charge schedule is normative and target-independent, so it may not be
/// derived from the executing target's pointer width: the derivation gave 32
/// on a 64-bit host and 24 on wasm32, which is the runtime the pallet executes
/// in, while `spec/xqvm/SPEC.md` and the published documentation both state
/// 32. That made the deployed VM enforce a schedule nothing in this repository
/// reproduced.
const LINEAR_ENTRY_BYTES: u64 = 32;

/// Bytes charged per nonzero quadratic coefficient. See [`LINEAR_ENTRY_BYTES`]
/// for the factor of two and for why the rate is a literal; the key here is an
/// index pair rather than a single index.
const QUAD_ENTRY_BYTES: u64 = 48;

/// Bytes an equality expansion over `n` terms is charged, worst case.
///
/// The count it prices is `n` linear terms and one quadratic term per
/// unordered pair, each at its own rate.
///
/// Saturating throughout, so an `n` large enough to overflow the arithmetic
/// yields `u64::MAX` and is rejected by the budget rather than wrapping into a
/// small charge. The count is a worst case: repeated indices collide on the
/// same map key and cancelling coefficients are removed again, so an expansion
/// can write fewer entries than it is charged for.
fn equality_expansion_bytes(n: u64) -> u64 {
    let pairs = n.saturating_mul(n.saturating_sub(1)) / 2;
    n.saturating_mul(LINEAR_ENTRY_BYTES)
        .saturating_add(pairs.saturating_mul(QUAD_ENTRY_BYTES))
}

/// Bytes one whole [`XqmxModel`] costs to duplicate.
///
/// Priced the way the allocator and the coefficient writes charged to build
/// it: the declared size at [`VARIABLE_BYTES`] plus one entry per non-zero
/// coefficient. A write that left a coefficient at zero removed its entry,
/// so the copy does not count it (`spec/xqvm/SPEC.md`, `xqmx`). Measuring the
/// copy the same way the original was measured is what keeps a copy from
/// being cheaper than the thing it copies.
fn model_bytes(m: &XqmxModel) -> u64 {
    let size = u64::try_from(m.size).unwrap_or(u64::MAX);
    let linear = u64::try_from(m.linear_len()).unwrap_or(u64::MAX);
    let quadratic = u64::try_from(m.quadratic_len()).unwrap_or(u64::MAX);
    size.saturating_mul(VARIABLE_BYTES)
        .saturating_add(linear.saturating_mul(LINEAR_ENTRY_BYTES))
        .saturating_add(quadratic.saturating_mul(QUAD_ENTRY_BYTES))
}

/// Bytes one whole [`RegVal`] costs to duplicate.
///
/// The rates are the schedule's own, applied to the same program-visible
/// quantities the allocating opcodes charge for, so a value costs the same
/// to copy as it cost to build. `Unset` is free because there is nothing to
/// copy.
fn regval_bytes(val: &RegVal) -> u64 {
    let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    match val {
        RegVal::Unset => 0,
        RegVal::Int(_) => VARIABLE_BYTES,
        RegVal::VecInt(v) => count(v.len()).saturating_mul(VEC_ELEMENT_BYTES),
        RegVal::VecXqmx(v) => v
            .iter()
            .fold(0u64, |acc, m| acc.saturating_add(model_bytes(m))),
        RegVal::Model(m) => model_bytes(m),
        RegVal::Sample(s) => count(s.values.len()).saturating_mul(VARIABLE_BYTES),
    }
}

/// The XQVM bytecode interpreter.
///
/// # Examples
///
/// ```rust
/// use xqvm::Vm;
/// use xqvm::InstructionBuilder;
///
/// let mut b = InstructionBuilder::new();
/// b.emit_push(6).emit_push(7).emit_mul().emit_halt();
/// let program = b.build().unwrap();
///
/// let mut vm = Vm::new();
/// vm.run(&program).unwrap();
/// assert_eq!(vm.stack(), &[42]);
/// ```
#[derive(Debug)]
pub struct Vm {
    stack: Vec<i64>,
    regs: Vec<RegVal>,
    loop_stack: Vec<LoopFrame>,
    calldata: Vec<RegVal>,
    outputs: Vec<RegVal>,
    step_limit: u64,
    steps: u64,
    /// Instructions dispatched by the last run. Distinct from `steps`, which
    /// counts metered cost units: an opcode whose work scales with the
    /// program's own data charges more than one step for one dispatch.
    instructions: u64,
    memory_limit: u64,
    memory_used: u64,
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

impl Vm {
    /// Create a new VM with default settings.
    pub fn new() -> Self {
        Self {
            stack: Vec::new(),
            regs: {
                let mut v = Vec::with_capacity(256);
                v.resize_with(256, || RegVal::Unset);
                v
            },
            loop_stack: Vec::new(),
            calldata: Vec::new(),
            outputs: Vec::new(),
            step_limit: DEFAULT_STEP_LIMIT,
            steps: 0,
            instructions: 0,
            memory_limit: DEFAULT_MEMORY_LIMIT,
            memory_used: 0,
        }
    }

    /// Set calldata slots available to the program via `INPUT`.
    ///
    /// Any [`RegVal`] can be placed in a calldata slot and loaded into a
    /// register using `INPUT`.  This allows passing models, samples, and
    /// vectors between programs without extra assembly instructions.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use xqvm::Vm;
    /// use xqvm::RegVal;
    /// use xqvm::{InstructionBuilder, Register};
    ///
    /// let mut vm = Vm::new();
    /// vm.set_calldata(vec![RegVal::Int(7)]);
    ///
    /// let mut b = InstructionBuilder::new();
    /// b.emit_push(0).emit_input(Register(0)).emit_halt();
    /// let program = b.build().unwrap();
    /// vm.run(&program).unwrap();
    /// assert_eq!(vm.register(0), &RegVal::Int(7));
    /// ```
    pub fn set_calldata(&mut self, data: Vec<RegVal>) -> &mut Self {
        self.calldata = data;
        self
    }

    /// Set the number of output slots writable by the program via `OUTPUT`.
    ///
    /// Slots are initialised to [`RegVal::Unset`]. Use [`Vm::outputs`] after
    /// execution to inspect results; `Unset` means the slot was never written.
    pub fn set_output_slots(&mut self, n: usize) -> &mut Self {
        self.outputs = vec![RegVal::Unset; n];
        self
    }

    /// Set the maximum number of instructions that may execute.
    ///
    /// The limit is exact: it bounds instructions executed, so `0` permits no
    /// instructions at all and a program whose first instruction is reached
    /// under it fails with
    /// [`Error::StepLimitExceeded`](crate::Error::StepLimitExceeded). A
    /// program that ends -- by `HALT` or by running off the end of the
    /// stream -- having executed at most `limit` instructions succeeds.
    ///
    /// For an unbounded run, say so explicitly with
    /// [`set_unlimited_steps`](Self::set_unlimited_steps).
    ///
    /// # Note for embedders
    ///
    /// Until 0.4.0 this method treated `0` as "unlimited". That made a zero
    /// budget the most dangerous value a caller could pass rather than the
    /// safest, which is the wrong way round for anything that takes a step
    /// limit from untrusted input.
    pub fn set_step_limit(&mut self, limit: u64) -> &mut Self {
        self.step_limit = limit;
        self
    }

    /// Remove the step limit, allowing the program to run to completion.
    ///
    /// Only safe where the caller controls the program or can abandon the
    /// thread. A program that never halts will not return.
    ///
    /// Equivalent to `set_step_limit(u64::MAX)`. The step counter is a
    /// `u64`, so a run whose count would pass `u64::MAX` still fails with
    /// [`Error::StepLimitExceeded`](crate::Error::StepLimitExceeded) rather
    /// than reporting a clamped count.
    pub fn set_unlimited_steps(&mut self) -> &mut Self {
        self.step_limit = u64::MAX;
        self
    }

    /// Set the allocation budget, in bytes, for a single [`run`](Self::run).
    ///
    /// Every instruction that allocates a sample buffer, declares model
    /// variables, grows a vec, or expands constraint coefficients is charged
    /// against this budget before it allocates; an instruction that cannot pay
    /// fails with [`Error::MemoryLimitExceeded`] and allocates nothing. The
    /// default is 1 GiB.
    ///
    /// The budget is *cumulative*, not a high-water mark of live memory:
    /// bytes are charged when they are allocated and are never refunded, so a
    /// loop that allocates and discards cannot spend more than the budget in
    /// total. Pass `u64::MAX` for an effectively unlimited budget -- unlike a
    /// step limit of `0`, there is no sentinel value here.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use xqvm::{Error, InstructionBuilder, Register, Vm};
    ///
    /// // A three-instruction program that asks for a 1 GiB sample.
    /// let mut b = InstructionBuilder::new();
    /// b.emit_push(1 << 27).emit_bsmx(Register(0)).emit_halt();
    /// let program = b.build().unwrap();
    ///
    /// let mut vm = Vm::new();
    /// vm.set_memory_limit(1 << 20); // 1 MiB
    /// let err = vm.run(&program).unwrap_err();
    /// assert!(matches!(err, Error::MemoryLimitExceeded { .. }));
    /// ```
    pub fn set_memory_limit(&mut self, bytes: u64) -> &mut Self {
        self.memory_limit = bytes;
        self
    }

    /// Return the configured allocation budget in bytes.
    pub fn memory_limit(&self) -> u64 {
        self.memory_limit
    }

    /// Return the bytes charged against the budget by the last
    /// [`run`](Self::run) call.
    pub fn memory_used(&self) -> u64 {
        self.memory_used
    }

    /// Return the current stack (bottom first).
    pub fn stack(&self) -> &[i64] {
        &self.stack
    }

    /// Return the output slots written by `OUTPUT`.
    pub fn outputs(&self) -> &[RegVal] {
        &self.outputs
    }

    /// Return the value of register `r`.
    pub fn register(&self, r: u8) -> &RegVal {
        self.regs
            .get(usize::from(r))
            .unwrap_or_else(|| unreachable!("register slot {} always valid in a 256-slot file", r))
    }

    /// Write `val` into register `r`.
    ///
    /// Use this to pre-load registers before calling [`run`](Self::run),
    /// for example when passing a model or a vec between programs.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use xqvm::Vm;
    /// use xqvm::RegVal;
    /// use xqvm::InstructionBuilder;
    ///
    /// let mut vm = Vm::new();
    /// vm.set_register(0, RegVal::Int(42));
    ///
    /// let mut b = InstructionBuilder::new();
    /// b.emit_load(xqvm::Register(0)).emit_halt();
    /// let program = b.build().unwrap();
    /// vm.run(&program).unwrap();
    /// assert_eq!(vm.stack(), &[42]);
    /// ```
    pub fn set_register(&mut self, r: u8, val: RegVal) -> &mut Self {
        *self.regs.get_mut(usize::from(r)).unwrap_or_else(|| {
            unreachable!("register slot {} always valid in a 256-slot file", r)
        }) = val;
        self
    }

    /// Return the number of steps executed by the last [`run`](Self::run) call.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Return the number of instructions dispatched by the last
    /// [`run`](Self::run) call.
    ///
    /// Distinct from [`steps`](Self::steps): a tracer numbers instructions,
    /// an embedder prices steps. See `spec/xqvm/METERING.md`.
    pub fn instructions(&self) -> u64 {
        self.instructions
    }

    /// Reset the VM to its initial state.
    ///
    /// Restores everything a run touches to the state a freshly-constructed
    /// [`Vm`] is in: the value stack, the register file, the loop stack, the
    /// step and memory counters, the output slots, the calldata and the
    /// outputs themselves. The configured budgets ([`set_step_limit`] and
    /// [`set_memory_limit`]) are settings rather than run state and survive.
    ///
    /// Clearing the outputs and the calldata is the point. Leaving them
    /// standing meant a reused VM answered with the previous run's outputs,
    /// returning `[42]` where a fresh VM returns `[]`. A host that resets and runs again must call
    /// [`set_calldata`] and [`set_output_slots`] again too, exactly as it
    /// does after [`Vm::new`].
    ///
    /// [`set_step_limit`]: Self::set_step_limit
    /// [`set_memory_limit`]: Self::set_memory_limit
    /// [`set_calldata`]: Self::set_calldata
    /// [`set_output_slots`]: Self::set_output_slots
    ///
    /// # Examples
    ///
    /// ```rust
    /// use xqvm::{InstructionBuilder, Register, Vm};
    ///
    /// let mut b = InstructionBuilder::new();
    /// b.emit_push(42).emit_stow(Register(0));
    /// b.emit_push(0).emit_output(Register(0)).emit_halt();
    /// let program = b.build().unwrap();
    ///
    /// let mut vm = Vm::new();
    /// vm.set_output_slots(1);
    /// vm.run(&program).unwrap();
    /// assert_eq!(vm.outputs().len(), 1);
    ///
    /// vm.reset();
    /// assert!(vm.outputs().is_empty());
    /// ```
    pub fn reset(&mut self) {
        self.stack.clear();
        self.regs.iter_mut().for_each(|r| *r = RegVal::Unset);
        self.loop_stack.clear();
        self.calldata.clear();
        self.outputs.clear();
        self.steps = 0;
        self.instructions = 0;
        self.memory_used = 0;
    }

    /// Execute a [`Program`].
    ///
    /// Executes the instruction stream of `program`. Inline constants are
    /// encoded directly in `PUSH1`..`PUSH8` instructions -- no separate
    /// constant pool is needed.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] on any runtime fault (stack underflow, bad jump, etc.).
    pub fn run(&mut self, program: &Program) -> Result<(), Error> {
        self.run_trace(&mut NoopTracer, program)
    }

    /// Execute a [`Program`] with a [`Tracer`].
    ///
    /// Behaves identically to [`run`](Self::run) but invokes `tracer.on_step`
    /// after every instruction, providing a snapshot of the VM state, and
    /// `tracer.poll` between instructions every [`Tracer::POLL_INTERVAL`]
    /// metered steps when that interval is not zero.
    ///
    /// When `T` is [`NoopTracer`], the compiler eliminates all tracing
    /// overhead via dead-code elimination.
    ///
    /// # Errors
    ///
    /// Returns [`Error`] on any runtime fault, or [`Error::TraceFailed`] if
    /// `tracer.on_step` or `tracer.poll` returns an error.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "`self.steps < self.step_limit` is checked immediately above, so the step counter stops at u64::MAX rather than wrapping (`spec/xqvm/SPEC.md`'s Step budget)"
    )]
    pub fn run_trace<T: Tracer>(&mut self, tracer: &mut T, program: &Program) -> Result<(), Error>
    where
        T::Error: core::fmt::Display,
    {
        let mut cursor = Cursor::new(program.code());
        let table = program.jump_table();
        self.steps = 0;
        self.instructions = 0;
        self.memory_used = 0;
        let mut next_poll = T::POLL_INTERVAL;
        let mut base_limit = self.base_limit::<T>(next_poll);

        // Probe for the next instruction before charging: the limit bounds
        // instructions executed, so a program that ends -- HALT or end of
        // stream -- having executed exactly `step_limit` instructions
        // succeeds, and `steps()` never counts the probe: the loop shape is
        // `while pc < len`.
        while let Some(item) = cursor.next_instruction() {
            // The base charge is checked against `base_limit`, the step
            // limit lowered to the next poll, so a polling tracer adds no
            // comparison to an instruction between polls.
            if !self.try_charge_steps_base(base_limit) {
                let next_pos = item.as_ref().ok().map(|&(pos, _)| pos);
                base_limit = self.poll_then_charge_base(tracer, next_pos, &mut next_poll)?;
            }
            self.instructions += 1;
            let (pos, instr) = item.map_err(Error::from)?;

            let result = if T::ENABLED {
                // Snapshot read registers before dispatch.
                let read_slots = instr.read_registers();
                let read_regs: Vec<(u8, RegVal)> = read_slots
                    .as_slice()
                    .iter()
                    .filter_map(|&i| Some((i, self.regs.get(usize::from(i))?.clone())))
                    .collect();

                // Snapshot written register values before dispatch.
                let write_slots = instr.written_registers();
                let pre_write: Vec<RegVal> = write_slots
                    .as_slice()
                    .iter()
                    .filter_map(|&i| self.regs.get(usize::from(i)).cloned())
                    .collect();

                // Execute the instruction.
                let result = self.dispatch(pos, instr)?;

                // Collect registers that actually changed.
                let written_regs: Vec<(u8, RegVal)> = write_slots
                    .as_slice()
                    .iter()
                    .zip(pre_write.iter())
                    .filter_map(|(&i, pre)| {
                        let cur = self.regs.get(usize::from(i))?;
                        (cur != pre).then(|| (i, cur.clone()))
                    })
                    .collect();

                let state = StepState {
                    pos,
                    step: self.instructions,
                    instruction: &instr,
                    stack: &self.stack,
                    read_regs: &read_regs,
                    written_regs: &written_regs,
                    loop_depth: self.loop_stack.len(),
                };

                tracer
                    .on_step(&state)
                    .map_err(|e| Self::trace_failed(pos, &e))?;

                result
            } else {
                self.dispatch(pos, instr)?
            };

            match result {
                StepResult::Continue => {}
                StepResult::Halt => break,
                StepResult::Jump(label) => {
                    let target = table.get(label).ok_or(Error::InvalidLabel { pos, label })?;
                    cursor.seek(target).map_err(Error::from)?;
                }
                StepResult::Seek(target) => {
                    cursor.seek(target).map_err(Error::from)?;
                }
                StepResult::StartLoop { kind } => {
                    if self.loop_stack.len() >= Self::LOOP_LIMIT {
                        return Err(Error::LoopStackOverflow { pos });
                    }
                    let body_start = cursor.pos();
                    self.loop_stack.push(LoopFrame { kind, body_start });
                }
                #[expect(
                    clippy::arithmetic_side_effects,
                    reason = "one `depth` step per instruction scanned, and the stream is bounded by `spec/xqvm/ENCODING.md`'s u32 `code_len`; the decrement runs only while `depth >= 1` because reaching 0 breaks"
                )]
                StepResult::SkipLoop => {
                    // Skipping an empty loop body decodes forward through the
                    // instruction stream to the matching NEXT. That scan is
                    // O(body length) work the program chose to buy, so every
                    // instruction it consumes pays `BASE_STEPS` just as a
                    // dispatched one does. Charged before the instruction is
                    // decoded, matching the main loop. Skipped instructions
                    // are metered but not dispatched, so they are not counted
                    // in `instructions()` (QUI-1056).
                    let mut depth: u32 = 1;
                    loop {
                        let Some(item) = cursor.next_instruction() else {
                            return Err(Error::UnmatchedLoop { pos });
                        };
                        self.charge_steps_base()?;
                        let (_scan_pos, scan_instr) = item.map_err(Error::from)?;
                        match scan_instr {
                            Instruction::Range {} | Instruction::Iter { .. } => depth += 1,
                            Instruction::Next {} => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        Ok(())
    }

    /// The cold path of a base charge that failed `base_limit`: a poll is
    /// due, the budget is spent, or both. Returns the next `base_limit`.
    ///
    /// The poll runs first, before the instruction at `next_pos` is charged,
    /// and is skipped when that instruction failed to decode (`None`), since
    /// the decode error ends the run anyway. The budget's own charge then
    /// decides exactly as it does without a poll.
    #[cold]
    fn poll_then_charge_base<T: Tracer>(
        &mut self,
        tracer: &mut T,
        next_pos: Option<usize>,
        next_poll: &mut u64,
    ) -> Result<u64, Error>
    where
        T::Error: core::fmt::Display,
    {
        if T::POLL_INTERVAL != 0 && self.steps >= *next_poll {
            if let Some(pos) = next_pos {
                tracer.poll().map_err(|e| Self::trace_failed(pos, &e))?;
            }
            *next_poll = self.steps.saturating_add(T::POLL_INTERVAL);
        }
        self.charge_steps_base()?;
        Ok(self.base_limit::<T>(*next_poll))
    }

    /// The total [`run_trace`](Self::run_trace) checks a base charge
    /// against: the step limit, lowered to `next_poll` when `T` polls.
    fn base_limit<T: Tracer>(&self, next_poll: u64) -> u64 {
        if T::POLL_INTERVAL == 0 {
            self.step_limit
        } else {
            self.step_limit.min(next_poll)
        }
    }

    /// The fault a tracer callback's error becomes, at the instruction `pos`.
    fn trace_failed(pos: usize, error: &impl core::fmt::Display) -> Error {
        Error::TraceFailed {
            pos,
            message: format!("{error}"),
        }
    }
}

// ---- define the dispatcher-generating macro ----

macro_rules! impl_dispatch {
    (
        $( ($code:literal, $variant:ident, $mnem:literal, $doc:literal,
            $_stack:expr, {$($field:ident: $ftype:ty),*}) ),*
        $(,)?
    ) => {
        impl Vm {
            fn dispatch(
                &mut self,
                pos: usize,
                instr: Instruction,
            ) -> Result<StepResult, Error> {
                match instr {
                    $(
                        Instruction::$variant { $($field),* } => {
                            ::pastey::paste! {
                                self.[<exec_ $variant:snake>](pos $(, $field)*)
                            }
                        }
                    )*
                }
            }
        }
    };
}

opcodes!(impl_dispatch);

// ---- hand-written instruction handlers ----

impl Vm {
    // -- helpers --

    fn pop(&mut self, pos: usize) -> Result<i64, Error> {
        self.stack.pop().ok_or(Error::StackUnderflow { pos })
    }

    /// Stack depth limit required by the spec.
    const STACK_LIMIT: usize = 8192;

    /// Loop-nesting limit required by the spec.
    ///
    /// `RANGE` and `ITER` each push a frame and only `NEXT` pops one, so a
    /// program that jumps back over a loop header without running its `NEXT`
    /// grows the loop stack without bound -- and a `LoopFrame` is not charged
    /// against the allocation budget, so nothing else bounds it either. The
    /// value stack has been capped since the first release; this is the same
    /// cap on the other stack.
    const LOOP_LIMIT: usize = 8192;

    fn push_stack(&mut self, v: i64, pos: usize) -> Result<(), Error> {
        if self.stack.len() >= Self::STACK_LIMIT {
            return Err(Error::StackOverflow { pos });
        }
        self.stack.push(v);
        Ok(())
    }

    /// Charge `units` of execution against the step budget.
    ///
    /// Callers charge *before* they do the work, so an instruction that
    /// cannot pay does none of it -- the same discipline as [`charge`], and
    /// for the same reason: the budget is a bound on what a program can make
    /// the host do, which is worth nothing if the work happens first.
    fn charge_steps(&mut self, pos: usize, units: u64) -> Result<(), Error> {
        self.charge_steps_at(Some(pos), units)
    }

    /// Charge the base cost every instruction pays before dispatch. Levied
    /// before the instruction is decoded, so it carries no position.
    fn charge_steps_base(&mut self) -> Result<(), Error> {
        self.charge_steps_at(None, metering::BASE_STEPS)
    }

    /// Charge the base cost if the total stays within `limit`, and report
    /// whether it did. The run loop's fast path: on `false` nothing was
    /// charged, and [`charge_steps_base`](Self::charge_steps_base) decides.
    #[inline]
    fn try_charge_steps_base(&mut self, limit: u64) -> bool {
        match self.steps.checked_add(metering::BASE_STEPS) {
            Some(total) if total <= limit => {
                self.steps = total;
                true
            }
            _ => false,
        }
    }

    /// The accumulation is exact, for the reason [`charge`](Self::charge)
    /// gives: a saturating total is admitted at `step_limit = u64::MAX`, so
    /// the budget would stop binding at its own ceiling. A count that does
    /// not fit a `u64` exceeds every `u64` limit, so overflow is
    /// [`Error::StepLimitExceeded`] and `steps()` never reports a clamped
    /// value (`spec/xqvm/METERING.md`'s The Step Counter).
    fn charge_steps_at(&mut self, pos: Option<usize>, units: u64) -> Result<(), Error> {
        match self.steps.checked_add(units) {
            Some(total) if total <= self.step_limit => {
                self.steps = total;
                Ok(())
            }
            _ => Err(Error::StepLimitExceeded {
                pos,
                requested: units,
                used: self.steps,
                limit: self.step_limit,
            }),
        }
    }

    /// Charge `bytes` against the allocation budget.
    ///
    /// Callers must charge *before* they allocate. Letting the allocator fail
    /// instead is not an option for the embedders that matter: inside a Wasm
    /// runtime a failed allocation traps the whole execution rather than
    /// returning an error the host can map to a dispatch error.
    ///
    /// The accumulation is exact rather than saturating. A saturating total
    /// is not merely imprecise at the top of the range, it stops refusing:
    /// at `memory_limit = u64::MAX` the saturated total is `u64::MAX` too,
    /// which is not *greater than* the limit, so the charge is admitted and
    /// the budget stops binding at its own ceiling. A cost that does not fit
    /// a `u64` exceeds every `u64` budget by definition, so overflow is
    /// [`Error::MemoryLimitExceeded`] and there is no second answer to pick.
    /// The step budget in [`Vm::charge_steps_at`] follows the same rule.
    fn charge(&mut self, pos: usize, bytes: u64) -> Result<(), Error> {
        let Some(total) = self.memory_used.checked_add(bytes) else {
            return Err(Error::MemoryLimitExceeded {
                pos,
                requested: bytes,
                used: self.memory_used,
                limit: self.memory_limit,
            });
        };
        if total > self.memory_limit {
            return Err(Error::MemoryLimitExceeded {
                pos,
                requested: bytes,
                used: self.memory_used,
                limit: self.memory_limit,
            });
        }
        self.memory_used = total;
        Ok(())
    }

    /// Charge for `count` XQMX variables. See [`VARIABLE_BYTES`].
    fn charge_variables(&mut self, pos: usize, count: usize) -> Result<(), Error> {
        self.charge_variable_count(pos, widen(count))
    }

    /// Charge for `count` XQMX variables given as a charge-width count.
    ///
    /// The one place the byte cost of a variable count is computed, so that
    /// an allocator's operand and a model's growth are priced identically.
    ///
    /// A cost that does not fit a `u64` is refused rather than clamped. A
    /// clamp would read as `u64::MAX` bytes, which at `memory_limit =
    /// u64::MAX` is affordable -- the budget would stop binding exactly
    /// where the request is largest. The true cost exceeds every `u64`
    /// budget, so the refusal is forced rather than chosen, and it is the
    /// answer an implementation with unbounded integers gives too.
    fn charge_variable_count(&mut self, pos: usize, count: u64) -> Result<(), Error> {
        match count.checked_mul(VARIABLE_BYTES) {
            Some(bytes) => self.charge(pos, bytes),
            // `requested` is reported saturated: the field is a `u64` and
            // the true cost is what will not fit one. Conformance compares
            // fault identity and never reads it.
            None => Err(Error::MemoryLimitExceeded {
                pos,
                requested: u64::MAX,
                used: self.memory_used,
                limit: self.memory_limit,
            }),
        }
    }

    /// Validate, charge for, and convert an allocator's size operand.
    ///
    /// The order is normative and the whole point of the helper: reject a
    /// negative size, charge the budget off the `i64`, range-check against
    /// [`MAX_ALLOCATION_SIZE`], and only then narrow to `usize`. Charging
    /// before the conversion is what keeps the fault identity
    /// target-independent -- a negative size raises
    /// [`Error::InvalidAllocation`] on every target and an oversized one
    /// raises [`Error::MemoryLimitExceeded`] on every target, including the
    /// wasm32 runtime the Substrate pallet executes in, where `usize` is 32
    /// bits wide and a `usize::try_from` would otherwise decide the answer.
    ///
    /// The charge alone only carried that as far as the budgets that make
    /// it certain to refuse first, which is every limit below
    /// `2^32 * VARIABLE_BYTES` (32 GiB). Above that a size past a 32-bit
    /// target's address space was charged successfully and then decided by
    /// the narrowing: `InvalidAllocation` on wasm32 and a sparse model on a
    /// 64-bit host. The [`MAX_ALLOCATION_SIZE`] range check closes that at
    /// every budget, and closes it to `InvalidAllocation` on both.
    ///
    /// It sits after the charge rather than before it so that no program
    /// which runs today changes its fault identity: under any ordinary
    /// budget an oversized size still exhausts the budget at step two and
    /// raises [`Error::MemoryLimitExceeded`], exactly as it did before. The
    /// `usize::try_from` below is kept as the type-level proof that the
    /// conversion is total -- the range check leaves it no way to fail.
    fn allocation_size(&mut self, pos: usize, size: i64) -> Result<usize, Error> {
        if size < 0 {
            return Err(Error::InvalidAllocation { pos, size });
        }
        // The sign was rejected above, so this conversion is total.
        self.charge_variable_count(pos, u64::try_from(size).unwrap_or(0))?;
        model_size(size, pos)
    }

    /// Charge `bytes` for one coefficient written into `reg`, but only when
    /// `reg` holds a model.
    ///
    /// A model stores its coefficients sparsely, so writing one can create a
    /// map entry. A sample writes into a buffer that was charged when it was
    /// allocated, so it costs nothing further. Writing a coefficient that
    /// already exists is charged too: the alternative is measuring the map
    /// before and after every write, and the step limit already bounds how
    /// many of these a program can run.
    fn charge_coefficient(&mut self, pos: usize, reg: Register, bytes: u64) -> Result<(), Error> {
        if matches!(self.reg(reg), RegVal::Model(_)) {
            self.charge(pos, bytes)?;
        }
        Ok(())
    }

    /// Charge for one copy of `bytes` worth of value cloned into a register
    /// or an output slot. See [`regval_bytes`] and [`model_bytes`] for the
    /// measurement.
    ///
    /// `LVAL` charges here too, for a model it clones out of a loop frame.
    ///
    /// `OUTPUT` and `INPUT` both duplicate a whole register: `OUTPUT` clones
    /// it into an output slot the host keeps after the run, `INPUT` clones a
    /// calldata entry into a register. Neither had a charge site, so the only
    /// guards were a slot bound and an `Unset` check -- and `run_trace` does
    /// not clear `outputs`, which makes those copies live memory no other
    /// charge site ever sees. At the 1 GiB default and the CLI's 16 slots,
    /// `PUSH 134217728 / BSMX r0` spends the budget exactly and thirty-five
    /// further instructions then reach roughly 17 GiB resident with
    /// `memory_used()` still reading 1073741824.
    ///
    /// The copy is charged rather than the overwritten slot refunded, which
    /// keeps the budget cumulative: charges are never given back, so an
    /// output-and-overwrite loop cannot spend more than the budget in total.
    fn charge_clone(&mut self, pos: usize, bytes: u64) -> Result<(), Error> {
        self.charge(pos, bytes)
    }

    /// Charge the step cost of one coefficient write into `reg`, but only
    /// when `reg` holds a model. The byte twin is [`charge_coefficient`];
    /// the reasoning about samples and repeated writes is identical.
    fn charge_coefficient_steps(&mut self, pos: usize, reg: Register) -> Result<(), Error> {
        if matches!(self.reg(reg), RegVal::Model(_)) {
            self.charge_steps(pos, COEFF_WRITE_STEPS)?;
        }
        Ok(())
    }

    /// Charge the step cost of one linear write into `reg`: a coefficient
    /// write on a model, an indexed write (`VEC_WRITE_STEPS`) on
    /// a sample's assignment.
    fn charge_line_write_steps(&mut self, pos: usize, reg: Register) -> Result<(), Error> {
        match self.reg(reg) {
            RegVal::Model(_) => self.charge_steps(pos, COEFF_WRITE_STEPS),
            RegVal::Sample(_) => self.charge_steps(pos, metering::VEC_WRITE_STEPS),
            _ => Ok(()),
        }
    }

    /// Charge a row or column scan over `cells` cells of `reg`, which
    /// [`Vm::grid_shape`] has already validated as a model or a sample.
    ///
    /// One `GRID_CELL_STEPS` per cell, and on a model at least
    /// `MODEL_LOOKUP_STEPS`. `GRID_CELL_STEPS` is priced for a scan whose
    /// lookups overlap; a one-cell scan has nothing to overlap with, and its
    /// result can index the next scan, so without the floor a program could
    /// resize a model to one column and read it through `ROWSUM` for less than
    /// `GETLINE` charges for the same descent.
    fn charge_grid_scan_steps(
        &mut self,
        pos: usize,
        reg: Register,
        cells: usize,
    ) -> Result<(), Error> {
        let per_cell = widen(cells).saturating_mul(GRID_CELL_STEPS);
        let steps = match self.reg(reg) {
            RegVal::Model(_) => per_cell.max(metering::MODEL_LOOKUP_STEPS),
            _ => per_cell,
        };
        self.charge_steps(pos, steps)
    }

    /// Charge the worst-case cost of an equality expansion over `n` terms.
    /// See [`equality_expansion_bytes`].
    fn charge_equality_expansion(&mut self, pos: usize, n: usize) -> Result<(), Error> {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        self.charge(pos, equality_expansion_bytes(n))
    }

    fn reg(&self, r: Register) -> &RegVal {
        self.regs.get(usize::from(r.slot())).unwrap_or_else(|| {
            unreachable!("register slot {} always valid in a 256-slot file", r.slot())
        })
    }

    fn reg_mut(&mut self, r: Register) -> &mut RegVal {
        self.regs.get_mut(usize::from(r.slot())).unwrap_or_else(|| {
            unreachable!("register slot {} always valid in a 256-slot file", r.slot())
        })
    }

    /// Borrow the `vec<int>` in `r` in place, as an operand of `EQUALITY`,
    /// `ATLEAST` or `ATLEASTW`.
    ///
    /// A slice of the register's own storage, not a copy: a copy is heap the
    /// allocation budget never sees. An unset register reports
    /// [`Error::RegisterType`] with `got: "unset"`, as these three always
    /// have, rather than the [`Error::UnsetRegister`] of
    /// [`Vm::require_vec_int`].
    fn vec_int_operand(&self, r: Register) -> Result<&[i64], Error> {
        self.reg(r)
            .as_vec_int()
            .map(Vec::as_slice)
            .map_err(|e| Error::RegisterType {
                reg: r.slot(),
                expected: "vec<int>",
                got: e.actual.kind_name(),
            })
    }

    /// Borrow the model in `model` mutably, beside the operand vecs
    /// [`Vm::vec_int_operand`] has already accepted, read in place.
    ///
    /// The register file is split around the model's slot, so the model and
    /// its operands are disjoint borrows of one file and no operand is copied
    /// or moved out to make room for the mutable one. Two operands may name
    /// the same register; both borrows of it are shared.
    ///
    /// The model register is discriminated here and nowhere earlier, which
    /// keeps its type check after the charge (`spec/xqvm/SPEC.md`, error
    /// precedence).
    ///
    /// # Errors
    /// [`Error::RegisterType`] when `model` does not hold a model. That
    /// covers a program naming one register as both the model and an
    /// operand: the register passed as a `vec<int>`, so it fails here.
    ///
    /// # Panics
    /// If an operand does not hold a `vec<int>`. The caller validated each
    /// through [`Vm::vec_int_operand`] and no register has been written
    /// since; an operand sharing the model's slot is rejected above.
    fn model_beside_operands<const N: usize>(
        &mut self,
        model: Register,
        operands: [Register; N],
    ) -> Result<(&mut XqmxModel, [&[i64]; N]), Error> {
        let slot = usize::from(model.slot());
        let Some((below, from_model)) = self.regs.split_at_mut_checked(slot) else {
            unreachable!("register slot {slot} always valid in a 256-slot file")
        };
        let Some((target, above)) = from_model.split_first_mut() else {
            unreachable!("register slot {slot} always valid in a 256-slot file")
        };
        let m = target.as_model_mut().map_err(|e| Error::RegisterType {
            reg: model.slot(),
            expected: "model",
            got: e.actual.kind_name(),
        })?;
        let (below, above) = (&*below, &*above);
        let vecs = operands.map(|r| {
            let operand = usize::from(r.slot());
            let held = match operand.checked_sub(slot) {
                None => below.get(operand),
                Some(past) => past.checked_sub(1).and_then(|i| above.get(i)),
            };
            match held {
                Some(RegVal::VecInt(v)) => v.as_slice(),
                _ => unreachable!(
                    "operand register r{} was read as a vec<int> before the charge",
                    r.slot()
                ),
            }
        });
        Ok((m, vecs))
    }

    /// Raise unless `r` holds a vec of either kind.
    ///
    /// Separated from the arms that consume the vec so that a caller can
    /// discriminate the register kind without also borrowing its contents.
    ///
    /// An unset register raises [`Error::UnsetRegister`] rather than
    /// [`Error::RegisterType`]. The two are distinct fault identities in
    /// `spec/xqvm/SPEC.md`'s Faults table -- `UnsetRegister` for a register
    /// never written, `TypeMismatch` for one holding the wrong kind -- so
    /// folding "never written" into the type arm reports the wrong one. `LOAD` and `OUTPUT`
    /// already discriminate the two; this is the helper that did not.
    fn require_vec(&self, pos: usize, r: Register) -> Result<(), Error> {
        match self.reg(r) {
            RegVal::VecInt(_) | RegVal::VecXqmx(_) => Ok(()),
            RegVal::Unset => Err(Error::UnsetRegister { pos, reg: r.slot() }),
            other => Err(Error::RegisterType {
                reg: r.slot(),
                expected: "vec",
                got: other.kind().kind_name(),
            }),
        }
    }

    /// Raise unless `r` holds a `vec<int>` specifically.
    ///
    /// The narrower counterpart to [`Vm::require_vec`], for the opcodes whose
    /// element type is fixed rather than either vec kind. It discriminates
    /// `Unset` from a wrong value kind for the same reason, and it borrows
    /// immutably, so a caller can validate a register it is about to take a
    /// mutable borrow of and validate a second register in between.
    fn require_vec_int(&self, pos: usize, r: Register) -> Result<(), Error> {
        match self.reg(r) {
            RegVal::VecInt(_) => Ok(()),
            RegVal::Unset => Err(Error::UnsetRegister { pos, reg: r.slot() }),
            other => Err(Error::RegisterType {
                reg: r.slot(),
                expected: "vec<int>",
                got: other.kind().kind_name(),
            }),
        }
    }

    // -- Control flow --

    #[expect(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires &mut self and Result<StepResult, Error> for all exec methods"
    )]
    fn exec_nop(&mut self, _pos: usize) -> Result<StepResult, Error> {
        Ok(StepResult::Continue)
    }

    #[expect(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires &mut self and Result<StepResult, Error> for all exec methods"
    )]
    fn exec_target(&mut self, _pos: usize) -> Result<StepResult, Error> {
        Ok(StepResult::Continue)
    }

    #[expect(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires &mut self and Result<StepResult, Error> for all exec methods"
    )]
    fn exec_jump1(&mut self, _pos: usize, label: u8) -> Result<StepResult, Error> {
        Ok(StepResult::Jump(u16::from(label)))
    }

    #[expect(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires &mut self and Result<StepResult, Error> for all exec methods"
    )]
    fn exec_jump2(&mut self, _pos: usize, label: u16) -> Result<StepResult, Error> {
        Ok(StepResult::Jump(label))
    }

    fn exec_jump_i1(&mut self, pos: usize, label: u8) -> Result<StepResult, Error> {
        let cond = self.pop(pos)?;
        if cond != 0 {
            Ok(StepResult::Jump(u16::from(label)))
        } else {
            Ok(StepResult::Continue)
        }
    }

    fn exec_jump_i2(&mut self, pos: usize, label: u16) -> Result<StepResult, Error> {
        let cond = self.pop(pos)?;
        if cond != 0 {
            Ok(StepResult::Jump(label))
        } else {
            Ok(StepResult::Continue)
        }
    }

    fn exec_next(&mut self, pos: usize) -> Result<StepResult, Error> {
        // Extract the values we need before mutating the loop stack.
        let (should_loop, body_start) = {
            let frame = self
                .loop_stack
                .last_mut()
                .ok_or(Error::NoActiveLoop { pos })?;
            match &mut frame.kind {
                LoopKind::Range { current, end } => {
                    // Checked, not bare: `SPEC.md`'s overflow rule covers loop
                    // control. `RANGE` now range-checks `start + count`, so
                    // `current` can no longer reach `i64::MAX` with an
                    // iteration left to run and this cannot fire from
                    // bytecode -- it is the second half of the same guard,
                    // kept so the invariant is enforced where it is relied on
                    // rather than only where it is established.
                    *current = current
                        .checked_add(1)
                        .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
                    let looping = *current < *end;
                    (looping, frame.body_start)
                }
                #[expect(
                    clippy::arithmetic_side_effects,
                    reason = "`index` walks `elements` and the frame is popped once it reaches the length, so the ITER cursor is bounded by a live Vec length"
                )]
                LoopKind::Iter {
                    elements, index, ..
                } => {
                    *index += 1;
                    let looping = *index < elements.len();
                    (looping, frame.body_start)
                }
            }
        };

        if should_loop {
            Ok(StepResult::Seek(body_start))
        } else {
            let _ = self.loop_stack.pop();
            Ok(StepResult::Continue)
        }
    }

    fn exec_lidx(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        // Per `spec/xqvm/SPEC.md` (`LIDX`), copy the current loop index into `reg`.
        // For `RANGE` loops the values *are* indices, so `LIDX` and `LVAL`
        // produce the same result. For `ITER` loops `LIDX` reports the
        // *original* vec position (`start_offset + index`), so loop bodies
        // can reach back into the source vec by absolute index even after
        // `ITER` slicing.
        let frame = self.loop_stack.last().ok_or(Error::NoActiveLoop { pos })?;
        let value = match &frame.kind {
            LoopKind::Range { current, .. } => *current,
            LoopKind::Iter {
                start_offset,
                index,
                ..
            } => i64::try_from(start_offset.saturating_add(*index)).unwrap_or(i64::MAX),
        };
        *self
            .regs
            .get_mut(usize::from(reg.slot()))
            .unwrap_or_else(|| unreachable!("register slot always valid")) = RegVal::Int(value);
        Ok(StepResult::Continue)
    }

    fn exec_l_val(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        // `LVAL` for an `Xqmx` element clones a model out of the loop frame,
        // and cloning a model clones its coefficient maps. Compute that cost
        // in a scoped pre-pass -- reading only the sizes, not cloning
        // anything -- so both charges land before the actual clone below
        // rather than after it (QUI-1056). The bytes are `model_bytes`, the
        // one price `INPUT`, `OUTPUT` and `ITER` charge for the same copy;
        // without it a loop body could clone a model per frame that the
        // allocation budget never saw (QUI-2545). Bytes come before steps,
        // per the error-precedence rule in `spec/xqvm/SPEC.md`.
        let (copy_bytes, copy_steps) = {
            let frame = self.loop_stack.last().ok_or(Error::NoActiveLoop { pos })?;
            match &frame.kind {
                LoopKind::Range { .. } => (0u64, 0u64),
                LoopKind::Iter {
                    elements, index, ..
                } => match elements {
                    IterElements::Int(_) => (0u64, 0u64),
                    IterElements::Xqmx(v) => {
                        let idx = *index;
                        let m = v.get(idx).ok_or(Error::IndexOutOfBounds {
                            pos,
                            index: i64::try_from(idx).unwrap_or(i64::MAX),
                            len: v.len(),
                        })?;
                        (
                            model_bytes(m),
                            widen(m.linear_len().saturating_add(m.quadratic_len()))
                                .saturating_mul(COEFF_WRITE_STEPS),
                        )
                    }
                },
            }
        };
        self.charge_clone(pos, copy_bytes)?;
        self.charge_steps(pos, copy_steps)?;

        let frame = self.loop_stack.last().ok_or(Error::NoActiveLoop { pos })?;
        match &frame.kind {
            LoopKind::Range { current, .. } => {
                *self
                    .regs
                    .get_mut(usize::from(reg.slot()))
                    .unwrap_or_else(|| unreachable!("register slot always valid")) =
                    RegVal::Int(*current);
            }
            LoopKind::Iter {
                elements, index, ..
            } => {
                let idx = *index;
                let val = match elements {
                    IterElements::Int(v) => {
                        RegVal::Int(*v.get(idx).ok_or(Error::IndexOutOfBounds {
                            pos,
                            index: i64::try_from(idx).unwrap_or(i64::MAX),
                            len: v.len(),
                        })?)
                    }
                    IterElements::Xqmx(v) => RegVal::Model(
                        v.get(idx)
                            .ok_or(Error::IndexOutOfBounds {
                                pos,
                                index: i64::try_from(idx).unwrap_or(i64::MAX),
                                len: v.len(),
                            })?
                            .clone(),
                    ),
                };
                *self
                    .regs
                    .get_mut(usize::from(reg.slot()))
                    .unwrap_or_else(|| unreachable!("register slot always valid")) = val;
            }
        }
        Ok(StepResult::Continue)
    }

    fn exec_range(&mut self, pos: usize) -> Result<StepResult, Error> {
        let count = self.pop(pos)?;
        let start = self.pop(pos)?;
        if count <= 0 {
            return Ok(StepResult::SkipLoop);
        }
        // The exclusive bound is checked, not wrapped. `SPEC.md` ranges its
        // overflow rule over every i64 operation the VM performs on a
        // program's behalf, and loop control is not carved out of it. Wrapping
        // made `PUSH 2^63-2 / PUSH 3 / RANGE / LIDX r0 / NEXT / HALT` run one
        // iteration where exact integer arithmetic runs three, with
        // different register contents and different step counts -- and step
        // count is metering on a chain that prices per step.
        let end = start
            .checked_add(count)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        Ok(StepResult::StartLoop {
            kind: LoopKind::Range {
                current: start,
                end,
            },
        })
    }

    fn exec_iter(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        // Per `spec/xqvm/SPEC.md` (`ITER`): pop `end_idx`, then `start_idx`, read
        // the source vec from `reg`, and copy `vec[start_idx..end_idx]` into
        // the loop frame. The slice is duplicated so that mutations to the
        // source vec inside the loop body do not affect what `LVAL` sees.
        // `LIDX` later reports `start_offset + index` as the absolute vec
        // position. Errors:
        //
        //   * `RegisterType`        -- `reg` does not hold a vec
        //   * `IndexOutOfBounds`    -- `start_idx` or `end_idx` is negative
        //                              or greater than `vec.len()`
        //
        // If `start_idx >= end_idx` the slice is empty and the body is
        // skipped, per the empty-loop-skip clause in `spec/xqvm/ISA.md`. An
        // earlier comment here justified do-while semantics as "mirroring the
        // existing RANGE behaviour", but RANGE skips on `count <= 0`, so that
        // reading was mistaken and the two openers had drifted apart.
        let end = self.pop(pos)?;
        let start = self.pop(pos)?;
        // The register kind is discriminated before the skip, not after it:
        // `ITER` carries a `read` effect on `reg` that the checker's static
        // type system depends on, and skipping the loop without ever
        // resolving the register discards it. `spec/xqvm/ISA.md`'s `ITER` row
        // orders the steps register-read-before-skip and its error clause has
        // no emptiness carve-out. Returning `SkipLoop` first made
        // `INPUT r0 / PUSH 1 / PUSH 1 / ITER r0 / NEXT / ...` complete and
        // write outputs where 0.3.x aborted with a register-type fault, on a
        // program the checker admits because `INPUT` writes `RegType::Any`.
        self.require_vec(pos, reg)?;
        if start >= end {
            return Ok(StepResult::SkipLoop);
        }
        // The copy is charged: a loop frame is only popped by `NEXT`, so a
        // back-edge that re-enters an `ITER` without reaching its `NEXT` piles
        // up one copy of the slice per execution.
        match self.reg(reg) {
            RegVal::VecInt(v) => {
                let len = v.len();
                let (start_offset, range) = resolve_iter_slice(pos, start, end, len)?;
                self.charge_variables(pos, range.len())?;
                self.charge_steps(pos, widen(range.len()).saturating_mul(ELEMENT_COPY_STEPS))?;
                let v = self
                    .reg(reg)
                    .as_vec_int()
                    .unwrap_or_else(|_| unreachable!("register still holds the vec just matched"));
                let copy = v
                    .get(range)
                    .unwrap_or_else(|| unreachable!("resolve_iter_slice already validated"))
                    .to_vec();
                Ok(StepResult::StartLoop {
                    kind: LoopKind::Iter {
                        elements: IterElements::Int(copy),
                        start_offset,
                        index: 0,
                    },
                })
            }
            RegVal::VecXqmx(v) => {
                let len = v.len();
                let (start_offset, range) = resolve_iter_slice(pos, start, end, len)?;
                // Cloning a model clones its coefficient maps, so charge for
                // what each one actually holds rather than per element.
                // `model_bytes` is the schedule's single measure of one model
                // copy: the same number `OUTPUT` and `INPUT` charge, so a
                // model does not get cheaper by being copied through a loop
                // header instead of a register.
                let (cost, step_cost) = v
                    .get(range.clone())
                    .unwrap_or_else(|| unreachable!("resolve_iter_slice already validated"))
                    .iter()
                    .fold((0u64, 0u64), |(bytes, steps), m| {
                        let terms = widen(m.linear_len().saturating_add(m.quadratic_len()));
                        (
                            bytes.saturating_add(model_bytes(m)),
                            steps.saturating_add(terms.saturating_mul(COEFF_WRITE_STEPS)),
                        )
                    });
                self.charge(pos, cost)?;
                self.charge_steps(pos, step_cost)?;
                let RegVal::VecXqmx(v) = self.reg(reg) else {
                    unreachable!("register still holds the vec just matched")
                };
                let copy = v
                    .get(range)
                    .unwrap_or_else(|| unreachable!("resolve_iter_slice already validated"))
                    .to_vec();
                Ok(StepResult::StartLoop {
                    kind: LoopKind::Iter {
                        elements: IterElements::Xqmx(copy),
                        start_offset,
                        index: 0,
                    },
                })
            }
            other => Err(Error::RegisterType {
                reg: reg.slot(),
                expected: "vec",
                got: other.kind().kind_name(),
            }),
        }
    }

    #[expect(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires &mut self and Result<StepResult, Error> for all exec methods"
    )]
    fn exec_halt(&mut self, _pos: usize) -> Result<StepResult, Error> {
        Ok(StepResult::Halt)
    }

    // -- Stack & register I/O --

    fn exec_push1(&mut self, pos: usize, val: [u8; 1]) -> Result<StepResult, Error> {
        self.push_stack(sign_extend_be(&val), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_push2(&mut self, pos: usize, val: [u8; 2]) -> Result<StepResult, Error> {
        self.push_stack(sign_extend_be(&val), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_push3(&mut self, pos: usize, val: [u8; 3]) -> Result<StepResult, Error> {
        self.push_stack(sign_extend_be(&val), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_push4(&mut self, pos: usize, val: [u8; 4]) -> Result<StepResult, Error> {
        self.push_stack(sign_extend_be(&val), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_push5(&mut self, pos: usize, val: [u8; 5]) -> Result<StepResult, Error> {
        self.push_stack(sign_extend_be(&val), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_push6(&mut self, pos: usize, val: [u8; 6]) -> Result<StepResult, Error> {
        self.push_stack(sign_extend_be(&val), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_push7(&mut self, pos: usize, val: [u8; 7]) -> Result<StepResult, Error> {
        self.push_stack(sign_extend_be(&val), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_push8(&mut self, pos: usize, val: [u8; 8]) -> Result<StepResult, Error> {
        self.push_stack(sign_extend_be(&val), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_pop(&mut self, pos: usize) -> Result<StepResult, Error> {
        let _ = self.pop(pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_copy(&mut self, pos: usize) -> Result<StepResult, Error> {
        let top = *self.stack.last().ok_or(Error::StackUnderflow { pos })?;
        self.push_stack(top, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_swap(&mut self, pos: usize) -> Result<StepResult, Error> {
        let len = self.stack.len();
        if len < 2 {
            return Err(Error::StackUnderflow { pos });
        }
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "`len < 2` returned StackUnderflow above"
        )]
        self.stack.swap(len - 1, len - 2);
        Ok(StepResult::Continue)
    }

    fn exec_load(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        if matches!(self.reg(reg), RegVal::Unset) {
            return Err(Error::UnsetRegister {
                pos,
                reg: reg.slot(),
            });
        }
        let v = self.reg(reg).as_int().map_err(|e| Error::RegisterType {
            reg: reg.slot(),
            expected: "int",
            got: e.actual.kind_name(),
        })?;
        self.push_stack(v, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_stow(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let v = self.pop(pos)?;
        *self.reg_mut(reg) = RegVal::Int(v);
        Ok(StepResult::Continue)
    }

    fn exec_input(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let idx = self.pop(pos)?;
        let usize_idx = usize::try_from(idx)
            .ok()
            .filter(|&i| i < self.calldata.len())
            .ok_or(Error::CallDataIndex {
                index: idx,
                len: self.calldata.len(),
            })?;
        // Charge before the clone: a calldata entry the host supplied is
        // duplicated into the register file, and the copy is as real as an
        // allocation the program made itself. Calldata can hold a model, and
        // cloning one clones its coefficient maps, so the step meter pays for
        // the same copy the byte budget does (QUI-1056).
        //
        // Deliberately no domain check on a sample arriving here. The
        // invariant QUI-1168 establishes is that `SETLINE` and `ADDLINE`
        // reject an out-of-domain write, not that a sample register always
        // holds in-domain values: `Vm::set_calldata` is the trusted-embedder
        // path and stays infallible. Host-supplied samples are validated at
        // the FFI boundary instead, where the extent checks (QUI-1164) also
        // live.
        let entry = self
            .calldata
            .get(usize_idx)
            .unwrap_or_else(|| unreachable!("usize_idx < calldata.len() checked above"));
        let bytes = regval_bytes(entry);
        let copy_cost = value_copy_steps(entry);
        self.charge_clone(pos, bytes)?;
        self.charge_steps(pos, copy_cost)?;
        let val = self
            .calldata
            .get(usize_idx)
            .unwrap_or_else(|| unreachable!("usize_idx < calldata.len() checked above"))
            .clone();
        *self.reg_mut(reg) = val;
        Ok(StepResult::Continue)
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires Result<StepResult, Error> for all exec methods"
    )]
    fn exec_drop(&mut self, _pos: usize, reg: Register) -> Result<StepResult, Error> {
        *self.reg_mut(reg) = RegVal::Unset;
        Ok(StepResult::Continue)
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires Result<StepResult, Error> for all exec methods"
    )]
    fn exec_sclr(&mut self, _pos: usize) -> Result<StepResult, Error> {
        self.stack.clear();
        Ok(StepResult::Continue)
    }

    fn exec_output(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let idx = self.pop(pos)?;
        // Charge before the clone, and before the two validations below.
        // The output slots survive the run, so this copy is live memory the
        // host holds on to; without a charge site a program can spend the
        // whole budget once and then hand the host an unbounded multiple of
        // it, one OUTPUT at a time.
        //
        // The charge precedes the slot bound and the unset check because
        // spec/xqvm/SPEC.md's error-precedence rule puts operand pops first,
        // then the charge, then type and range validation, and says in
        // as many words that an instruction may raise `MemoryLimitExceeded`
        // for work it would never have done "because ... the index it was
        // given is out of range". Validating first made a near-exhausted
        // budget plus an out-of-range slot raise `OutputIndex` where the spec
        // requires `MemoryLimitExceeded`. `regval_bytes` of an unset
        // register is 0, so an unset register still charges nothing and
        // still faults.
        let bytes = regval_bytes(self.reg(reg));
        // A register can hold a model, and cloning one clones its coefficient
        // maps -- O(model) work for one dispatch (QUI-1056).
        let copy_cost = value_copy_steps(self.reg(reg));
        self.charge_clone(pos, bytes)?;
        self.charge_steps(pos, copy_cost)?;
        if matches!(self.reg(reg), RegVal::Unset) {
            return Err(Error::UnsetRegister {
                pos,
                reg: reg.slot(),
            });
        }
        let usize_idx = usize::try_from(idx)
            .ok()
            .filter(|&i| i < self.outputs.len())
            .ok_or(Error::OutputIndex {
                index: idx,
                len: self.outputs.len(),
            })?;
        let val = self.reg(reg).clone();
        *self
            .outputs
            .get_mut(usize_idx)
            .unwrap_or_else(|| unreachable!("usize_idx < outputs.len() checked above")) = val;
        Ok(StepResult::Continue)
    }

    // -- Arithmetic --

    fn exec_add(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        let sum = a
            .checked_add(b)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(sum, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_sub(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        let difference = a
            .checked_sub(b)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(difference, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_mul(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        let product = a
            .checked_mul(b)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(product, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_div(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        if b == 0 {
            return Err(Error::DivisionByZero { pos });
        }
        // Floor division (rounds toward −∞), matching Python `a // b`.
        // Truncate first, then subtract 1 when the remainder is nonzero and
        // the operands have opposite signs. `i64::MIN / -1` is the one pair
        // whose quotient leaves the range; it raises rather than wrapping.
        let q = a
            .checked_div(b)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        let r = a
            .checked_rem(b)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        let floored = if r != 0 && (r ^ b) < 0 {
            q.checked_sub(1)
                .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?
        } else {
            q
        };
        self.push_stack(floored, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_modulo(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        if b == 0 {
            return Err(Error::DivisionByZero { pos });
        }
        // Divisor-sign modulo, matching Python `a % b`.
        // Adjust the C-style truncating remainder to have the same sign as `b`.
        //
        // `i64::MIN % -1` is the one pair `checked_rem` rejects, because the
        // division it performs internally overflows. The remainder itself is
        // 0, which is representable, so the normative rule -- raise only when
        // the *result* leaves the range -- says this yields 0 rather than
        // faulting. DIV differs: its quotient 2^63 genuinely has no i64.
        let r = a.checked_rem(b).unwrap_or(0);
        let m = if r != 0 && (r ^ b) < 0 {
            r.checked_add(b)
                .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?
        } else {
            r
        };
        self.push_stack(m, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_neg(&mut self, pos: usize) -> Result<StepResult, Error> {
        let a = self.pop(pos)?;
        let negated = a
            .checked_neg()
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(negated, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_sqr(&mut self, pos: usize) -> Result<StepResult, Error> {
        let a = self.pop(pos)?;
        let square = a
            .checked_mul(a)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(square, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_abs(&mut self, pos: usize) -> Result<StepResult, Error> {
        let a = self.pop(pos)?;
        let magnitude = a
            .checked_abs()
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(magnitude, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_min(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(a.min(b), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_max(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(a.max(b), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_inc(&mut self, pos: usize) -> Result<StepResult, Error> {
        let a = self.pop(pos)?;
        let incremented = a
            .checked_add(1)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(incremented, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_dec(&mut self, pos: usize) -> Result<StepResult, Error> {
        let a = self.pop(pos)?;
        let decremented = a
            .checked_sub(1)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(decremented, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_bit_len(&mut self, pos: usize) -> Result<StepResult, Error> {
        let a = self.pop(pos)?;
        let result = if a > 0 { i64::from(bit_length(a)) } else { 0 };
        self.push_stack(result, pos)?;
        Ok(StepResult::Continue)
    }

    // -- Comparison --

    fn exec_eq(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(i64::from(a == b), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_lt(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(i64::from(a < b), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_gt(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(i64::from(a > b), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_lte(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(i64::from(a <= b), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_gte(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(i64::from(a >= b), pos)?;
        Ok(StepResult::Continue)
    }

    // -- Logical boolean --

    fn exec_not(&mut self, pos: usize) -> Result<StepResult, Error> {
        let a = self.pop(pos)?;
        self.push_stack(i64::from(a == 0), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_and(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(i64::from(a != 0 && b != 0), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_or(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(i64::from(a != 0 || b != 0), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_xor(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(i64::from((a != 0) ^ (b != 0)), pos)?;
        Ok(StepResult::Continue)
    }

    // -- Bitwise --

    fn exec_b_and(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(a & b, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_b_or(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(a | b, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_b_xor(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        self.push_stack(a ^ b, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_b_not(&mut self, pos: usize) -> Result<StepResult, Error> {
        let a = self.pop(pos)?;
        self.push_stack(!a, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_shl(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        if !(0..64).contains(&b) {
            return Err(Error::InvalidShift { pos, amount: b });
        }
        // A shift that discards significant bits leaves the i64 range, so it
        // raises like any other overflowing operation. Shifting back recovers
        // the operand exactly when nothing was lost.
        //
        // Allow-list entry, outside `arithmetic_side_effects` because the wrap
        // is a method call: `spec/xqvm/SPEC.md`'s overflow rule tests the
        // result rather than the intermediate hardware operation, which is
        // exactly what wrapping and then shifting back does. `b` is in 0..64
        // by the guard above, so the `unwrap_or` is unreachable.
        let shifted = a.wrapping_shl(u32::try_from(b).unwrap_or(u32::MAX));
        if shifted >> b != a {
            return Err(Error::ArithmeticOverflow { pos: Some(pos) });
        }
        self.push_stack(shifted, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_shr(&mut self, pos: usize) -> Result<StepResult, Error> {
        let b = self.pop(pos)?;
        let a = self.pop(pos)?;
        if !(0..64).contains(&b) {
            return Err(Error::InvalidShift { pos, amount: b });
        }
        // Arithmetic (sign-preserving) right shift, per `spec/xqvm/ISA.md`
        // (`SHR`): the sign bit is replicated, so negative values stay negative
        // and `i64::MIN >> 1` halves the magnitude rather than overflowing.
        self.push_stack(a >> b, pos)?;
        Ok(StepResult::Continue)
    }

    // -- Allocators --
    //
    // Every allocator takes its size from the value stack, where any `i64` is
    // reachable in a single `PUSH`. Each one routes that value through
    // `allocation_size`, which validates the sign, charges the allocation
    // budget off the `i64`, and only then narrows to `usize`; a size that is
    // not an allocation, or a request that does not fit, leaves the target
    // register alone.

    fn exec_bqmx(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let size = self.pop(pos)?;
        let size = self.allocation_size(pos, size)?;
        *self.reg_mut(reg) = RegVal::Model(XqmxModel::new(Domain::Binary, size));
        Ok(StepResult::Continue)
    }

    fn exec_sqmx(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let size = self.pop(pos)?;
        let size = self.allocation_size(pos, size)?;
        *self.reg_mut(reg) = RegVal::Model(XqmxModel::new(Domain::Spin, size));
        Ok(StepResult::Continue)
    }

    fn exec_xqmx(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let k = self.pop(pos)?;
        let size = self.pop(pos)?;
        if k < 2 {
            return Err(Error::InvalidIntegerK { pos, k });
        }
        let size = self.allocation_size(pos, size)?;
        *self.reg_mut(reg) = RegVal::Model(XqmxModel::new(Domain::Integer(k), size));
        Ok(StepResult::Continue)
    }

    fn exec_bsmx(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let size = self.pop(pos)?;
        let size = self.allocation_size(pos, size)?;
        self.charge_steps(pos, widen(size).saturating_mul(SAMPLE_COPY_STEPS))?;
        *self.reg_mut(reg) = RegVal::Sample(XqmxSample::new(
            Domain::Binary,
            vec![Domain::Binary.default_value(); size],
        ));
        Ok(StepResult::Continue)
    }

    fn exec_ssmx(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let size = self.pop(pos)?;
        let size = self.allocation_size(pos, size)?;
        self.charge_steps(pos, widen(size).saturating_mul(SAMPLE_COPY_STEPS))?;
        *self.reg_mut(reg) = RegVal::Sample(XqmxSample::new(
            Domain::Spin,
            vec![Domain::Spin.default_value(); size],
        ));
        Ok(StepResult::Continue)
    }

    fn exec_xsmx(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let k = self.pop(pos)?;
        let size = self.pop(pos)?;
        if k < 2 {
            return Err(Error::InvalidIntegerK { pos, k });
        }
        let size = self.allocation_size(pos, size)?;
        self.charge_steps(pos, widen(size).saturating_mul(SAMPLE_COPY_STEPS))?;
        *self.reg_mut(reg) = RegVal::Sample(XqmxSample::new(
            Domain::Integer(k),
            vec![Domain::Integer(k).default_value(); size],
        ));
        Ok(StepResult::Continue)
    }

    // -- Vec allocators --
    //
    // `VEC`, `VECI` and `VECX` install an empty `Vec`, which allocates nothing.
    // Their storage is charged as it is created, by `VECPUSH` and `SLACK`.

    #[expect(
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires Result<StepResult, Error> for all exec methods"
    )]
    fn exec_vec(&mut self, _pos: usize, reg: Register) -> Result<StepResult, Error> {
        // Untyped vec -- becomes VecInt (integer vec is the default untyped container).
        *self.reg_mut(reg) = RegVal::VecInt(Vec::new());
        Ok(StepResult::Continue)
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires Result<StepResult, Error> for all exec methods"
    )]
    fn exec_vec_i(&mut self, _pos: usize, reg: Register) -> Result<StepResult, Error> {
        *self.reg_mut(reg) = RegVal::VecInt(Vec::new());
        Ok(StepResult::Continue)
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "dispatch macro requires Result<StepResult, Error> for all exec methods"
    )]
    fn exec_vec_x(&mut self, _pos: usize, reg: Register) -> Result<StepResult, Error> {
        *self.reg_mut(reg) = RegVal::VecXqmx(Vec::new());
        Ok(StepResult::Continue)
    }

    // -- Vector access --

    fn exec_vec_push(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let v = self.pop(pos)?;
        self.charge(pos, VEC_ELEMENT_BYTES)?;
        let vec = self
            .reg_mut(reg)
            .as_vec_int_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "vec<int>",
                got: e.actual.kind_name(),
            })?;
        vec.push(v);
        Ok(StepResult::Continue)
    }

    fn exec_vec_get(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let idx = self.pop(pos)?;
        if matches!(self.reg(reg), RegVal::VecInt(_)) {
            self.charge_steps(pos, metering::VEC_LOOKUP_STEPS)?;
        }
        let vec = self
            .reg(reg)
            .as_vec_int()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "vec<int>",
                got: e.actual.kind_name(),
            })?;
        let usize_idx = usize::try_from(idx).ok().filter(|&i| i < vec.len()).ok_or(
            Error::IndexOutOfBounds {
                pos,
                index: idx,
                len: vec.len(),
            },
        )?;
        self.push_stack(
            *vec.get(usize_idx)
                .unwrap_or_else(|| unreachable!("usize_idx < vec.len() checked above")),
            pos,
        )?;
        Ok(StepResult::Continue)
    }

    fn exec_vec_set(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let val = self.pop(pos)?;
        let idx = self.pop(pos)?;
        if matches!(self.reg(reg), RegVal::VecInt(_)) {
            self.charge_steps(pos, metering::VEC_WRITE_STEPS)?;
        }
        let vec = self
            .reg_mut(reg)
            .as_vec_int_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "vec<int>",
                got: e.actual.kind_name(),
            })?;
        let usize_idx = usize::try_from(idx).ok().filter(|&i| i < vec.len()).ok_or(
            Error::IndexOutOfBounds {
                pos,
                index: idx,
                len: vec.len(),
            },
        )?;
        *vec.get_mut(usize_idx)
            .unwrap_or_else(|| unreachable!("usize_idx < vec.len() checked above")) = val;
        Ok(StepResult::Continue)
    }

    fn exec_vec_len(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let len = match self.reg(reg) {
            RegVal::VecInt(v) => v.len(),
            RegVal::VecXqmx(v) => v.len(),
            other => {
                return Err(Error::RegisterType {
                    reg: reg.slot(),
                    expected: "vec",
                    got: other.kind().kind_name(),
                });
            }
        };
        // Vec lengths are bounded by isize::MAX ≤ i64::MAX on all supported platforms;
        // try_from never fails in practice.
        self.push_stack(i64::try_from(len).unwrap_or(i64::MAX), pos)?;
        Ok(StepResult::Continue)
    }

    #[expect(
        clippy::arithmetic_side_effects,
        reason = "`spec/xqvm/SPEC.md`'s overflow rule states that SLACK computes its powers of two only up to the largest one not exceeding `capacity`, so none of these operations overflows for a positive i64 `capacity` (pinned by the `slack_max_capacity` vector). `power > 0` consumes the final `wrapping_mul` to i64::MIN, so the loops run `bit_length(capacity)` times, at most 63; that bounds the charge and `i`"
    )]
    fn exec_slack(
        &mut self,
        pos: usize,
        indices: Register,
        coeffs: Register,
    ) -> Result<StepResult, Error> {
        let capacity = self.pop(pos)?;
        let start_index = self.pop(pos)?;
        // Both registers are discriminated before the empty-capacity skip,
        // and before either is mutated. `SLACK` carries a `mutate` effect on
        // both, and the checker's static type system depends on it:
        // `xqvm/src/checker/reg_type.rs` requires `vec<int>` of each, and
        // `RegType::Any` -- what `INPUT` writes -- satisfies that, so
        // `INPUT r0 / INPUT r1 / PUSH 0 / PUSH 0 / SLACK r0 r1` is
        // checker-clean and reaches here with two ints. Returning on
        // `capacity <= 0` before touching either register discarded the
        // effect and halted Ok where the spec requires a fault. Same rule,
        // and same reason, as `ITER`'s register-read-before-skip.
        //
        // Resolving both up front also fixes the order within the non-empty
        // path: the second register used to be discriminated only after the
        // first loop had already appended to the first, so a bad `coeffs`
        // left `indices` mutated by a faulting instruction.
        self.require_vec_int(pos, indices)?;
        self.require_vec_int(pos, coeffs)?;
        if capacity <= 0 {
            return Ok(StepResult::Continue);
        }
        // Both loops below run once per set bit position in `capacity`, so at
        // most 63 iterations each; charge for the entries they will append.
        let entries = u64::from(bit_length(capacity));
        self.charge(pos, entries.saturating_mul(2 * VEC_ELEMENT_BYTES))?;
        self.charge_steps(
            pos,
            entries.saturating_mul(2).saturating_mul(ELEMENT_COPY_STEPS),
        )?;
        // Append index entries to the indices register.
        {
            let vec = self
                .reg_mut(indices)
                .as_vec_int_mut()
                .unwrap_or_else(|_| unreachable!("require_vec_int already validated indices"));
            let mut power = 1i64;
            let mut i = 0i64;
            // `power > 0` guards against wrapping_mul overflow: once `power`
            // reaches 2^62 the next doubling wraps to i64::MIN, which would
            // otherwise be `<= capacity` and loop forever.
            while power > 0 && power <= capacity {
                // Checked: `start_index` comes straight off the value stack,
                // so `start_index + i` leaves the range for any start within
                // 63 of `i64::MAX`. `VECI r0 / VECI r1 / PUSH 2^63-1 /
                // PUSH 3 / SLACK r0, r1` charged 64 bytes and passed at any
                // default while iteration 2 panicked under `ci-test` and
                // wrapped under `release`.
                vec.push(
                    start_index
                        .checked_add(i)
                        .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?,
                );
                power = power.wrapping_mul(2);
                i += 1;
            }
        }
        // Append power-of-two coefficient entries to the coeffs register.
        {
            let vec = self
                .reg_mut(coeffs)
                .as_vec_int_mut()
                .unwrap_or_else(|_| unreachable!("require_vec_int already validated coeffs"));
            let mut power = 1i64;
            while power > 0 && power <= capacity {
                vec.push(power);
                power = power.wrapping_mul(2);
            }
        }
        Ok(StepResult::Continue)
    }

    // -- Index math --

    fn exec_idx_grid(&mut self, pos: usize) -> Result<StepResult, Error> {
        let cols = self.pop(pos)?;
        let col = self.pop(pos)?;
        let row = self.pop(pos)?;
        let index = row
            .checked_mul(cols)
            .and_then(|offset| offset.checked_add(col))
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(index, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_idx_triu(&mut self, pos: usize) -> Result<StepResult, Error> {
        let j = self.pop(pos)?;
        let i = self.pop(pos)?;
        let idx =
            crate::model::triu_index(i, j).ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        self.push_stack(idx, pos)?;
        Ok(StepResult::Continue)
    }

    // -- XQMX coefficient access --

    fn exec_get_line(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let i = self.pop(pos)?;
        match self.reg(reg) {
            RegVal::Model(_) => self.charge_steps(pos, metering::MODEL_LOOKUP_STEPS)?,
            RegVal::Sample(_) => self.charge_steps(pos, metering::VEC_LOOKUP_STEPS)?,
            _ => {}
        }
        let grid = self
            .reg(reg)
            .as_xqmx_grid()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model|sample",
                got: e.actual.kind_name(),
            })?;
        let size = grid.size();
        let usize_i = bounded_index(pos, i, size)?;
        self.push_stack(grid.linear(usize_i), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_set_line(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let val = self.pop(pos)?;
        let i = self.pop(pos)?;
        self.charge_coefficient(pos, reg, LINEAR_ENTRY_BYTES)?;
        self.charge_line_write_steps(pos, reg)?;
        let mut grid = self
            .reg_mut(reg)
            .as_xqmx_grid_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model|sample",
                got: e.actual.kind_name(),
            })?;
        let size = grid.size();
        let usize_i = bounded_index(pos, i, size)?;
        check_write_domain(pos, &grid, usize_i, val)?;
        grid.linear_set(usize_i, val);
        Ok(StepResult::Continue)
    }

    fn exec_add_line(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let delta = self.pop(pos)?;
        let i = self.pop(pos)?;
        self.charge_coefficient(pos, reg, LINEAR_ENTRY_BYTES)?;
        self.charge_line_write_steps(pos, reg)?;
        let mut grid = self
            .reg_mut(reg)
            .as_xqmx_grid_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model|sample",
                got: e.actual.kind_name(),
            })?;
        let size = grid.size();
        let usize_i = bounded_index(pos, i, size)?;
        // The domain applies to the result of the add, not the delta: a write
        // that leaves the domain raises, one that returns to it succeeds. The
        // sum is computed twice on the sample path, deliberately -- it keeps
        // `linear_add`'s sparse-aware model path untouched and keeps one error
        // type per function, at the cost of one instruction on a path that
        // already bounds-checks.
        if grid.write_domain().is_some() {
            let updated = grid
                .linear(usize_i)
                .checked_add(delta)
                .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
            check_write_domain(pos, &grid, usize_i, updated)?;
        }
        grid.linear_add(usize_i, delta).map_err(at_pos(pos))?;
        Ok(StepResult::Continue)
    }

    fn exec_get_quad(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let j = self.pop(pos)?;
        let i = self.pop(pos)?;
        if matches!(self.reg(reg), RegVal::Model(_)) {
            self.charge_steps(pos, metering::MODEL_QUAD_LOOKUP_STEPS)?;
        }
        let m = self.reg(reg).as_model().map_err(|e| Error::RegisterType {
            reg: reg.slot(),
            expected: "model",
            got: e.actual.kind_name(),
        })?;
        let usize_i = bounded_index(pos, i, m.size)?;
        let usize_j = bounded_index(pos, j, m.size)?;
        self.push_stack(m.get_quad(usize_i, usize_j), pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_set_quad(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let val = self.pop(pos)?;
        let j = self.pop(pos)?;
        let i = self.pop(pos)?;
        self.charge_coefficient(pos, reg, QUAD_ENTRY_BYTES)?;
        self.charge_coefficient_steps(pos, reg)?;
        let m = self
            .reg_mut(reg)
            .as_model_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model",
                got: e.actual.kind_name(),
            })?;
        let usize_i = bounded_index(pos, i, m.size)?;
        let usize_j = bounded_index(pos, j, m.size)?;
        m.set_quad(usize_i, usize_j, val);
        Ok(StepResult::Continue)
    }

    fn exec_add_quad(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let delta = self.pop(pos)?;
        let j = self.pop(pos)?;
        let i = self.pop(pos)?;
        self.charge_coefficient(pos, reg, QUAD_ENTRY_BYTES)?;
        self.charge_coefficient_steps(pos, reg)?;
        let m = self
            .reg_mut(reg)
            .as_model_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model",
                got: e.actual.kind_name(),
            })?;
        let usize_i = bounded_index(pos, i, m.size)?;
        let usize_j = bounded_index(pos, j, m.size)?;
        m.checked_add_quad(usize_i, usize_j, delta)
            .map_err(at_pos(pos))?;
        Ok(StepResult::Continue)
    }

    // -- XQMX grid --

    fn exec_resize(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let cols = self.pop(pos)?;
        let rows = self.pop(pos)?;
        if rows <= 0 || cols <= 0 {
            return Err(Error::InvalidGridDimensions { pos, rows, cols });
        }
        let usize_rows =
            usize::try_from(rows).map_err(|_| Error::InvalidGridDimensions { pos, rows, cols })?;
        let usize_cols =
            usize::try_from(cols).map_err(|_| Error::InvalidGridDimensions { pos, rows, cols })?;
        let mut grid = self
            .reg_mut(reg)
            .as_xqmx_grid_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model|sample",
                got: e.actual.kind_name(),
            })?;
        // A grid is a reinterpretation of variables the program already
        // declared and already paid for at allocation, so it cannot describe
        // cells that do not exist. Without this bound the four read-only grid
        // opcodes scan an arbitrary extent for one metered step: a size-4
        // model resized to `1 x 2^62` makes a single ROWSUM run for
        // geological time while charging nothing at all, which a step budget
        // cannot see and a memory budget is never asked about.
        //
        // The rule is `rows * cols <= size`, not `==`: EQUALITY, ATLEAST,
        // ATLEASTW and REDUCE append slack and auxiliary variables past the
        // grid. They only ever grow `size` and nothing shrinks it, so a grid
        // that fits when RESIZE runs still fits afterwards.
        if !grid_fits(usize_rows, usize_cols, grid.size()) {
            return Err(Error::InvalidGridDimensions { pos, rows, cols });
        }
        grid.set_grid(usize_rows, usize_cols);
        Ok(StepResult::Continue)
    }

    /// Validate `reg` as a grid and copy out its [`GridShape`], ending the
    /// borrow on `self` so the caller can charge the step budget before it
    /// scans. `ROWSUM`, `COLSUM`, `ROWFIND` and `COLFIND` all walk an extent
    /// the program chose, so the charge has to land between the validation
    /// and the walk (QUI-1056), and the borrow checker will not let a live
    /// `XqmxGridRef` span it.
    fn grid_shape(&self, reg: Register) -> Result<GridShape, Error> {
        let grid = self
            .reg(reg)
            .as_xqmx_grid()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model|sample",
                got: e.actual.kind_name(),
            })?;
        Ok(GridShape {
            rows: grid.rows(),
            cols: grid.cols(),
            size: grid.size(),
        })
    }

    /// Re-acquire a grid that [`Vm::grid_shape`] has already validated in this
    /// same dispatch. Nothing between the two can change the register.
    fn grid_checked(&self, reg: Register) -> crate::value::XqmxGridRef<'_> {
        self.reg(reg)
            .as_xqmx_grid()
            .unwrap_or_else(|_| unreachable!("register type checked by grid_shape"))
    }

    fn exec_row_find(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let value = self.pop(pos)?;
        let row = self.pop(pos)?;
        let line = self.grid_shape(reg)?.row(pos, row)?;
        // The scan below is O(cols) sparse lookups and `cols` is
        // program-controlled, so charge for the whole row before walking it
        // (QUI-1056). Charged after the index check so an out-of-range row
        // faults for the same reason it did before metering existed.
        self.charge_grid_scan_steps(pos, reg, line.len)?;
        let grid = self.grid_checked(reg);
        // The position along the row is the column. It is below `cols`,
        // which RESIZE took from an i64, so try_from never fails.
        let result = line
            .cells()
            .position(|cell| grid.linear(cell) == value)
            .map_or(-1, |col| i64::try_from(col).unwrap_or(-1));
        self.push_stack(result, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_col_find(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let value = self.pop(pos)?;
        let col = self.pop(pos)?;
        let line = self.grid_shape(reg)?.column(pos, col)?;
        // O(rows) sparse lookups over a program-controlled extent; charged
        // before the walk, after the index check. See ROWFIND.
        self.charge_grid_scan_steps(pos, reg, line.len)?;
        let grid = self.grid_checked(reg);
        // The position down the column is the row, below `rows`; see ROWFIND.
        let result = line
            .cells()
            .position(|cell| grid.linear(cell) == value)
            .map_or(-1, |row| i64::try_from(row).unwrap_or(-1));
        self.push_stack(result, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_row_sum(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let row = self.pop(pos)?;
        let line = self.grid_shape(reg)?.row(pos, row)?;
        // O(cols) sparse lookups over a program-controlled extent; charged
        // before the walk, after the index check. See ROWFIND.
        self.charge_grid_scan_steps(pos, reg, line.len)?;
        let grid = self.grid_checked(reg);
        let sum = sum_line(&grid, line, pos)?;
        self.push_stack(sum, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_col_sum(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let col = self.pop(pos)?;
        let line = self.grid_shape(reg)?.column(pos, col)?;
        // O(rows) sparse lookups over a program-controlled extent; charged
        // before the walk, after the index check. See ROWFIND.
        self.charge_grid_scan_steps(pos, reg, line.len)?;
        let grid = self.grid_checked(reg);
        let sum = sum_line(&grid, line, pos)?;
        self.push_stack(sum, pos)?;
        Ok(StepResult::Continue)
    }

    // -- Constraints --

    fn exec_one_hot_r(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let penalty = self.pop(pos)?;
        let row = self.pop(pos)?;
        // The expansion writes one linear term per column and one quadratic
        // term per pair of columns, so a single `ONEHOTR` costs O(cols^2) map
        // entries -- and `RESIZE` takes `cols` straight off the value stack.
        // Charge before expanding. A register holding something other than a
        // model charges nothing and falls through to the type error below.
        let cols = match self.reg(reg) {
            RegVal::Model(m) => m.cols,
            _ => 0,
        };
        self.charge_equality_expansion(pos, cols)?;
        self.charge_steps(pos, equality_expansion_steps(widen(cols)))?;
        let m = self
            .reg_mut(reg)
            .as_model_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model",
                got: e.actual.kind_name(),
            })?;
        require_binary(pos, reg, m)?;
        // Both halves of `spec/xqvm/ISA.md`'s grid precondition, on the same
        // check the read-only grid opcodes use. A model with no grid has no
        // row to constrain, and a row outside `[0, rows)` names variables the
        // program never declared: writing either one leaves the constraint
        // absent from -- or misplaced in -- a model that then solves cleanly
        // and answers wrongly. `usize::try_from(row)` alone accepted any
        // positive row, and `usize_row * m.cols` was the multiply that turned
        // `row = 2^62` on a 1x4 grid into a one-hot constraint on row 0.
        let line = GridShape::of_model(m).row(pos, row)?;
        add_one_hot(m, line, penalty, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_one_hot_c(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let penalty = self.pop(pos)?;
        let col = self.pop(pos)?;
        // O(rows^2) map entries in one step; see `exec_one_hot_r`.
        let rows = match self.reg(reg) {
            RegVal::Model(m) => m.rows,
            _ => 0,
        };
        self.charge_equality_expansion(pos, rows)?;
        self.charge_steps(pos, equality_expansion_steps(widen(rows)))?;
        let m = self
            .reg_mut(reg)
            .as_model_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model",
                got: e.actual.kind_name(),
            })?;
        require_binary(pos, reg, m)?;
        // The grid precondition, as in `exec_one_hot_r`. A column outside
        // `[0, cols)` cannot wrap the way a row can -- nothing multiplies by
        // it -- but its cells would still land outside the addressed column,
        // aliasing another column's variables or variables past `size`, so
        // the same check rejects it.
        let line = GridShape::of_model(m).column(pos, col)?;
        add_one_hot(m, line, penalty, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_exclude(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let penalty = self.pop(pos)?;
        let j = self.pop(pos)?;
        let i = self.pop(pos)?;
        self.charge(pos, QUAD_ENTRY_BYTES)?;
        // One quadratic coefficient written, priced like any other write.
        self.charge_steps(pos, COEFF_WRITE_STEPS)?;
        let m = self
            .reg_mut(reg)
            .as_model_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model",
                got: e.actual.kind_name(),
            })?;
        require_binary(pos, reg, m)?;
        // Penalise x_i * x_j = 1 (mutual exclusion).
        let i_idx = bounded_index(pos, i, m.size)?;
        let j_idx = bounded_index(pos, j, m.size)?;
        m.checked_add_quad(i_idx, j_idx, penalty)
            .map_err(at_pos(pos))?;
        Ok(StepResult::Continue)
    }

    fn exec_implies(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
        let penalty = self.pop(pos)?;
        let j = self.pop(pos)?;
        let i = self.pop(pos)?;
        self.charge(pos, LINEAR_ENTRY_BYTES + QUAD_ENTRY_BYTES)?;
        // One linear and one quadratic coefficient written.
        self.charge_steps(pos, 2 * COEFF_WRITE_STEPS)?;
        let m = self
            .reg_mut(reg)
            .as_model_mut()
            .map_err(|e| Error::RegisterType {
                reg: reg.slot(),
                expected: "model",
                got: e.actual.kind_name(),
            })?;
        require_binary(pos, reg, m)?;
        // Penalise x_i=1, x_j=0: penalty * x_i * (1 - x_j) = penalty*x_i - penalty*x_i*x_j.
        let i_idx = bounded_index(pos, i, m.size)?;
        let j_idx = bounded_index(pos, j, m.size)?;
        let neg_penalty = checked(penalty.checked_neg(), pos)?;
        m.checked_add_linear(i_idx, penalty).map_err(at_pos(pos))?;
        m.checked_add_quad(i_idx, j_idx, neg_penalty)
            .map_err(at_pos(pos))?;
        Ok(StepResult::Continue)
    }

    fn exec_equality(
        &mut self,
        pos: usize,
        model: Register,
        indices: Register,
        coeffs: Register,
    ) -> Result<StepResult, Error> {
        let penalty = self.pop(pos)?;
        let target = self.pop(pos)?;
        // Both operand vecs are read where they sit. Everything the charge
        // is sized from is taken off them here, so the borrows end before
        // the charge and are taken again, beside the model, after it.
        let idx_vec = self.vec_int_operand(indices)?;
        let coeff_vec = self.vec_int_operand(coeffs)?;
        let n = idx_vec.len();
        if n != coeff_vec.len() {
            return Err(Error::VecLengthMismatch {
                what: "indices",
                a: n,
                other: "coeffs",
                b: coeff_vec.len(),
            });
        }
        // The expansion is quadratic in the number of terms, and `EQUALITY`
        // also grows the model to cover the largest index it was handed --
        // both from vec contents the program controls. Charge for the growth
        // and the expansion before either happens.
        let current_size = match self.reg(model) {
            RegVal::Model(m) => m.size,
            _ => 0,
        };
        // `needed` stays an `i64` until it has been charged for, and is
        // narrowed only after `model_size` has passed it -- the allocator
        // validation order in `spec/xqvm/SPEC.md`, which governs a grown
        // size as much as an allocated one.
        //
        // Narrowing here instead, as this did, let the executing target
        // decide the fault: on wasm32 an index past a 32-bit width failed
        // `usize::try_from`, collapsed `needed` to zero and charged
        // nothing, leaving `indices_to_usize` below to raise
        // `IndexOutOfBounds`, while a 64-bit host charged the full growth
        // and raised `MemoryLimitExceeded`. That split was
        // reachable at the default budget, not only above the 32 GiB one
        // `allocation_size` needs, and wasm32 is where the pallet runs.
        //
        // A negative maximum index clamps to zero rather than faulting, so
        // an all-negative index vec still grows the model by nothing and
        // raises `IndexOutOfBounds` at `indices_to_usize`, as before.
        //
        // `max_idx + 1` overflows only at `i64::MAX`, and that one index
        // clamps up rather than down. Clamping it to zero, as this did,
        // charged nothing and fell through to `IndexOutOfBounds` where the
        // exact growth, `2^63` variables, raises `MemoryLimitExceeded` --
        // the same divergence the narrowing above caused, on one index
        // value, at the shipped default budget. `i64::MAX` is one variable
        // short of the exact `2^63`, which the charge cannot see: both
        // exceed every `u64` budget by more than a factor of four, so both
        // are refused for the same reason.
        let needed = idx_vec
            .iter()
            .max()
            .map_or(0, |&max_idx| max_idx.saturating_add(1))
            .max(0);
        let current = i64::try_from(current_size).unwrap_or(i64::MAX);
        let growth = u64::try_from(needed.saturating_sub(current)).unwrap_or(0);
        // Priced through `charge_variable_count`, the one place a variable
        // count becomes bytes, rather than the local `saturating_mul` this
        // was alone in using. A clamped cost reads as `u64::MAX` bytes,
        // which at `memory_limit = u64::MAX` is affordable; no program
        // reaches this charge with the budget still untouched, so the clamp
        // was refused by the accumulating `checked_add` instead and no
        // vector can tell the two apart. It is priced here the way every
        // other growth and every allocator operand is priced, so that the
        // reachability argument is not what the agreement rests on.
        self.charge_variable_count(pos, growth)?;
        self.charge_equality_expansion(pos, n)?;
        self.charge_steps(pos, equality_expansion_steps(widen(n)))?;
        let (m, [idx_vec, coeff_vec]) = self.model_beside_operands(model, [indices, coeffs])?;
        require_binary(pos, model, m)?;
        let needed = model_size(needed, pos)?;
        if needed > m.size {
            m.size = needed;
        }
        let idx_us = indices_to_usize(idx_vec, pos, m.size)?;
        let terms = idx_us.iter().copied().zip(coeff_vec.iter().copied());
        expand_equality(m, terms, target, penalty, pos)?;
        Ok(StepResult::Continue)
    }

    #[expect(
        clippy::arithmetic_side_effects,
        reason = "`1 <= k <= n_i64` is checked above so the excess is in `0..n_i64`"
    )]
    fn exec_at_least(
        &mut self,
        pos: usize,
        model: Register,
        indices: Register,
    ) -> Result<StepResult, Error> {
        let penalty = self.pop(pos)?;
        let k = self.pop(pos)?;
        // Read in place for its length alone; the indices themselves are
        // borrowed again, beside the model, after the charge.
        let n = self.vec_int_operand(indices)?.len();
        // `n` is bounded by isize::MAX ≤ i64::MAX on every
        // supported platform; try_from never fails in practice.
        let n_i64 = i64::try_from(n).unwrap_or(i64::MAX);
        if k <= 0 || k > n_i64 {
            return Err(Error::IndexOutOfBounds {
                pos,
                index: k,
                len: n,
            });
        }
        let max_excess = n_i64 - k;
        // `max_excess > 0` is the positive input `bit_length` requires;
        // widening its u32 result to usize is lossless on every supported
        // target.
        let num_slacks = if max_excess <= 0 {
            0
        } else {
            bit_length(max_excess) as usize
        };
        // The slack variables grow the model, and the expansion is quadratic
        // in the total term count. Charge for both before either happens.
        self.charge_variables(pos, num_slacks)?;
        self.charge_equality_expansion(pos, n.saturating_add(num_slacks))?;
        self.charge_steps(
            pos,
            equality_expansion_steps(widen(n.saturating_add(num_slacks))),
        )?;
        let (m, [idx_vec]) = self.model_beside_operands(model, [indices])?;
        require_binary(pos, model, m)?;
        let slack_start = m.size;
        let idx_us = indices_to_usize(idx_vec, pos, slack_start)?;
        if num_slacks > 0 {
            grow_model(m, num_slacks, pos)?;
        }
        // The unit weight is applied to each index as it is expanded, so no
        // vec of ones is built, and the slack terms follow the indices
        // without being appended to anything.
        let terms = idx_us
            .iter()
            .copied()
            .zip(core::iter::repeat(1i64))
            .chain(slack_terms(slack_start, num_slacks));
        expand_equality(m, terms, k, penalty, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_at_least_w(
        &mut self,
        pos: usize,
        model: Register,
        indices: Register,
        coeffs: Register,
    ) -> Result<StepResult, Error> {
        let penalty = self.pop(pos)?;
        let k = self.pop(pos)?;
        // Read in place, as in `exec_equality`: the length and the weight sum
        // are taken here and the vecs are borrowed again after the charge.
        let n = self.vec_int_operand(indices)?.len();
        let coeff_vec = self.vec_int_operand(coeffs)?;
        if n != coeff_vec.len() {
            return Err(Error::VecLengthMismatch {
                what: "indices",
                a: n,
                other: "coeffs",
                b: coeff_vec.len(),
            });
        }
        if k <= 0 {
            return Err(Error::IndexOutOfBounds {
                pos,
                index: k,
                len: n,
            });
        }
        // Weights are program-controlled, so the sum is accumulated in index
        // order with every partial sum checked: wrapping here would derive
        // the slack count from a wrapped excess (spec/xqvm/HLF.md).
        let weight_sum = coeff_vec
            .iter()
            .try_fold(0i64, |acc, &w| acc.checked_add(w))
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        let max_excess = weight_sum
            .checked_sub(k)
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })?;
        // See `exec_at_least` for the `bit_length` widening argument.
        let num_slacks = if max_excess <= 0 {
            0
        } else {
            bit_length(max_excess) as usize
        };
        self.charge_variables(pos, num_slacks)?;
        self.charge_equality_expansion(pos, n.saturating_add(num_slacks))?;
        self.charge_steps(
            pos,
            equality_expansion_steps(widen(n.saturating_add(num_slacks))),
        )?;
        let (m, [idx_vec, coeff_vec]) = self.model_beside_operands(model, [indices, coeffs])?;
        require_binary(pos, model, m)?;
        let slack_start = m.size;
        let idx_us = indices_to_usize(idx_vec, pos, slack_start)?;
        if num_slacks > 0 {
            grow_model(m, num_slacks, pos)?;
        }
        // The weights are read from their register and the slack terms
        // follow them; no combined coefficient vec is built.
        let terms = idx_us
            .iter()
            .copied()
            .zip(coeff_vec.iter().copied())
            .chain(slack_terms(slack_start, num_slacks));
        expand_equality(m, terms, k, penalty, pos)?;
        Ok(StepResult::Continue)
    }

    fn exec_reduce(&mut self, pos: usize, model: Register) -> Result<StepResult, Error> {
        let p_aux = self.pop(pos)?;
        let var_b = self.pop(pos)?;
        let var_a = self.pop(pos)?;
        // Rosenberg reduction adds one auxiliary variable, three quadratic
        // terms and one linear term.
        self.charge_variables(pos, 1)?;
        self.charge(pos, 3 * QUAD_ENTRY_BYTES + LINEAR_ENTRY_BYTES)?;
        // Three quadratic and one linear coefficient written.
        self.charge_steps(pos, 4 * COEFF_WRITE_STEPS)?;
        let m = self
            .reg_mut(model)
            .as_model_mut()
            .map_err(|e| Error::RegisterType {
                reg: model.slot(),
                expected: "model",
                got: e.actual.kind_name(),
            })?;
        require_binary(pos, model, m)?;
        let ua =
            usize::try_from(var_a)
                .ok()
                .filter(|&v| v < m.size)
                .ok_or(Error::IndexOutOfBounds {
                    pos,
                    index: var_a,
                    len: m.size,
                })?;
        let ub =
            usize::try_from(var_b)
                .ok()
                .filter(|&v| v < m.size)
                .ok_or(Error::IndexOutOfBounds {
                    pos,
                    index: var_b,
                    len: m.size,
                })?;
        let w = expand_reduce(m, ua, ub, p_aux, pos)?;
        // `model.size` is bounded by isize::MAX ≤ i64::MAX on every
        // supported platform; try_from never fails in practice.
        self.push_stack(i64::try_from(w).unwrap_or(i64::MAX), pos)?;
        Ok(StepResult::Continue)
    }

    // -- Energy --

    fn exec_energy(
        &mut self,
        pos: usize,
        model: Register,
        sample: Register,
    ) -> Result<StepResult, Error> {
        // Per `spec/xqvm/ISA.md` (`ENERGY`), the model register must hold a
        // Model and the sample register must hold a Sample; a Model passed in
        // the sample slot is rejected. `spec/xqvm/HLF.md` (`ENERGY`
        // Computation) gives the formula.
        //
        // The charge has two O(model) parts: a step for each sample element
        // and a step (`MODEL_TERM_STEPS`, or `MODEL_QUAD_TERM_STEPS` for a
        // quadratic term) for each coefficient accumulated. Only the second
        // is work: `ENERGY` reads the sample at each term's variables (`i`,
        // and `j` for a quadratic term), not every element, so the
        // per-element part is a conservative overcharge. Charge for both
        // before either happens, or a program can buy an arbitrarily large
        // model walk for one step (QUI-1056). The sample is read in place,
        // not copied: a copy would be a heap allocation the memory budget
        // never sees.
        // The model register is checked before the sample register, in
        // operand order, so that a program holding the wrong type in both
        // sees the model register's error. The order is normative -- see `spec/xqvm/METERING.md` (Conformance).
        let (linear, quadratic) = match self.reg(model) {
            RegVal::Model(m) => (m.linear_len(), m.quadratic_len()),
            other => {
                return Err(Error::RegisterType {
                    reg: model.slot(),
                    expected: "model",
                    got: other.kind().kind_name(),
                });
            }
        };
        let sample_len = match self.reg(sample) {
            RegVal::Sample(s) => s.values.len(),
            other => {
                return Err(Error::RegisterType {
                    reg: sample.slot(),
                    expected: "sample",
                    got: other.kind().kind_name(),
                });
            }
        };
        self.charge_steps(
            pos,
            model_eval_steps(widen(sample_len), widen(linear), widen(quadratic)),
        )?;
        let (RegVal::Model(m), RegVal::Sample(s)) = (self.reg(model), self.reg(sample)) else {
            unreachable!("model and sample register types checked above")
        };
        let energy = m.checked_energy(&s.values).map_err(at_pos(pos))?;
        self.push_stack(energy, pos)?;
        Ok(StepResult::Continue)
    }
}

// ---------------------------------------------------------------------------
// XQMX high-level expansion helpers
// ---------------------------------------------------------------------------

/// Expand P*(∑ aₖ·xₖ - b)² into linear and quadratic QUBO terms.
///
/// For binary variables (x² = x):
///   linear[idxₖ]       += P·aₖ·(aₖ - 2b)
///   quadratic[idxₖ,idxₘ] += 2P·aₖ·aₘ   for k < m
///
/// `terms` yields each `(idxₖ, aₖ)` once, in order, and is walked again for
/// the pairs, so it must be cheap to clone: the callers pass adapters over
/// borrowed slices rather than collecting the terms into a vec, which would
/// be heap the allocation budget never sees.
fn expand_equality(
    model: &mut XqmxModel,
    terms: impl Iterator<Item = (usize, i64)> + Clone,
    target: i64,
    penalty: i64,
    pos: usize,
) -> Result<(), Error> {
    let two_b = checked(target.checked_mul(2), pos)?;
    for (idx, a_k) in terms.clone() {
        let coefficient = checked(
            a_k.checked_sub(two_b)
                .and_then(|diff| a_k.checked_mul(diff))
                .and_then(|scaled| penalty.checked_mul(scaled)),
            pos,
        )?;
        model
            .checked_add_linear(idx, coefficient)
            .map_err(at_pos(pos))?;
    }
    let two_p = checked(penalty.checked_mul(2), pos)?;
    // Each term against every later one, in order: `rest` is what follows
    // the term just taken.
    let mut rest = terms;
    while let Some((idx_k, a_k)) = rest.next() {
        for (idx_m, a_m) in rest.clone() {
            let coefficient = checked(
                two_p
                    .checked_mul(a_k)
                    .and_then(|partial| partial.checked_mul(a_m)),
                pos,
            )?;
            model
                .checked_add_quad(idx_k, idx_m, coefficient)
                .map_err(at_pos(pos))?;
        }
    }
    Ok(())
}

/// The slack terms `ATLEAST` and `ATLEASTW` append to their expansion:
/// variable `slack_start + i` with coefficient `-2^i`, for `i` in
/// `0..num_slacks`.
///
/// Yielded lazily after the index terms rather than pushed onto a copy of
/// them.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "`num_slacks` is `bit_length` of a positive i64, so at most 63, and `1i64 << i` is in range for `i <= 62`. The callers grow the model through `grow_model` first, which bounds `slack_start + num_slacks` by `MAX_ALLOCATION_SIZE` on every target and so bounds `slack_start + i` with it. The allocation budget is deliberately not the justification -- it bounds the model in bytes, not in the target's `usize` (QUI-1315)"
)]
fn slack_terms(
    slack_start: usize,
    num_slacks: usize,
) -> impl Iterator<Item = (usize, i64)> + Clone {
    (0..num_slacks).map(move |i| (slack_start + i, -(1i64 << i)))
}

/// The extents of a grid register, copied out of it.
///
/// Named fields rather than a tuple: `rows` and `cols` are both `usize`, and a
/// positional pair is an argument order a caller can transpose without the
/// compiler noticing. A grid opcode turns its operand into a [`GridLine`]
/// through [`GridShape::row`] or [`GridShape::column`] and addresses cells
/// only through that line.
#[derive(Clone, Copy)]
struct GridShape {
    rows: usize,
    cols: usize,
    size: usize,
}

impl GridShape {
    fn of_model(m: &XqmxModel) -> Self {
        Self {
            rows: m.rows,
            cols: m.cols,
            size: m.size,
        }
    }

    /// Row `index`: `cols` cells, adjacent in the flat variable order.
    ///
    /// # Errors
    /// See [`GridShape::line_index`].
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "`line_index` proved `rows * cols` fits usize and `row < rows`, so `row * cols < rows * cols`"
    )]
    fn row(self, pos: usize, index: i64) -> Result<GridLine, Error> {
        let row = self.line_index(pos, index, self.rows)?;
        Ok(GridLine {
            start: row * self.cols,
            stride: 1,
            len: self.cols,
        })
    }

    /// Column `index`: `rows` cells, `cols` apart in the flat variable order.
    ///
    /// # Errors
    /// See [`GridShape::line_index`].
    fn column(self, pos: usize, index: i64) -> Result<GridLine, Error> {
        let col = self.line_index(pos, index, self.cols)?;
        Ok(GridLine {
            start: col,
            stride: self.cols,
            len: self.rows,
        })
    }

    /// Check the grid, then `index` against the `count` lines on its axis.
    ///
    /// Only [`GridShape::row`] and [`GridShape::column`] call this, each with
    /// its own axis's count directly above the addressing that count
    /// governs. That pairing is the point: the line count an index is checked
    /// against and the stride its cells are addressed with are chosen in one
    /// place, so no handler can check a row and address a column.
    ///
    /// Three things are required. The register must carry non-zero grid
    /// extents; their product must be addressable *and* within the register's
    /// declared `size`; and `index` must lie in `[0, count)`. An ungridded or
    /// unaddressable grid raises `InvalidGridDimensions` -- the same identity
    /// ONEHOTR/ONEHOTC raise without a grid -- and an out-of-range index
    /// raises `IndexOutOfBounds`, so an absent row is an error rather than a
    /// silent sum of zeroes.
    ///
    /// The grid check is [`grid_fits`], the rule `RESIZE` enforces, so no
    /// bytecode path reaches its failure arm. It stays as defence in depth,
    /// decided under QUI-1164: `xqffi` now rejects an unfit grid when Python
    /// constructs a model or sample, but `rows` and `cols` are public fields,
    /// so a Rust embedder can still install one through [`Vm::set_register`]
    /// or [`Vm::set_calldata`]. The check is what keeps [`GridLine::cells`]
    /// addressing declared variables. For the four read-only handlers an
    /// unchecked address would otherwise panic under `ci-test` and wrap under
    /// `release`; for the two ONEHOT handlers, which write, an index past
    /// `size` would create coefficients on variables the model never
    /// declared, because `XqmxModel::checked_add_linear` and
    /// `checked_add_quad` grow a sparse map with no bound of their own.
    fn line_index(self, pos: usize, index: i64, count: usize) -> Result<usize, Error> {
        if !grid_fits(self.rows, self.cols, self.size) {
            return Err(Error::InvalidGridDimensions {
                pos,
                rows: i64::try_from(self.rows).unwrap_or(i64::MAX),
                cols: i64::try_from(self.cols).unwrap_or(i64::MAX),
            });
        }
        usize::try_from(index)
            .ok()
            .filter(|&i| i < count)
            .ok_or(Error::IndexOutOfBounds {
                pos,
                index,
                len: count,
            })
    }
}

/// One validated row or column of a grid, as the flat indices of its cells.
///
/// Built only by [`GridShape::row`] and [`GridShape::column`], after the grid
/// and the line index have both been checked, so every cell it yields is a
/// variable the register declared (`spec/xqvm/ISA.md`'s XQMX Grid
/// precondition). `len` is the number of cells, which is what a scan charges
/// for.
#[derive(Clone, Copy)]
struct GridLine {
    start: usize,
    stride: usize,
    len: usize,
}

impl GridLine {
    /// The line's cells in order: along a row, or down a column.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "the constructors proved `rows * cols <= size` fits usize; the last cell is `row * cols + (cols - 1)` or `col + (rows - 1) * cols`, both below `rows * cols`"
    )]
    fn cells(self) -> impl Iterator<Item = usize> + Clone {
        let Self { start, stride, len } = self;
        (0..len).map(move |k| start + k * stride)
    }
}

/// Sum a grid line's coefficients for ROWSUM and COLSUM.
///
/// A reduction over coefficients is checked per partial sum
/// (`spec/xqvm/SPEC.md` overflow rule): wrapping here was observable.
fn sum_line(
    grid: &crate::value::XqmxGridRef<'_>,
    line: GridLine,
    pos: usize,
) -> Result<i64, Error> {
    line.cells().try_fold(0i64, |acc, cell| {
        acc.checked_add(grid.linear(cell))
            .ok_or(Error::ArithmeticOverflow { pos: Some(pos) })
    })
}

/// Expand `penalty * (sum(x) - 1)^2` over one grid line for ONEHOTR and
/// ONEHOTC: `-penalty` on every cell and `2 * penalty` on every pair.
///
/// Both scale factors are computed before any term is written, so an
/// overflowing penalty leaves the model untouched.
fn add_one_hot(m: &mut XqmxModel, line: GridLine, penalty: i64, pos: usize) -> Result<(), Error> {
    let neg_penalty = checked(penalty.checked_neg(), pos)?;
    let two_penalty = checked(penalty.checked_mul(2), pos)?;
    for cell in line.cells() {
        m.checked_add_linear(cell, neg_penalty)
            .map_err(at_pos(pos))?;
    }
    let mut rest = line.cells();
    while let Some(first) = rest.next() {
        for second in rest.clone() {
            m.checked_add_quad(first, second, two_penalty)
                .map_err(at_pos(pos))?;
        }
    }
    Ok(())
}

/// Wrap a checked-arithmetic result as an overflow at `pos`.
fn checked(value: Option<i64>, pos: usize) -> Result<i64, Error> {
    value.ok_or(Error::ArithmeticOverflow { pos: Some(pos) })
}

/// Place a model-layer fault at the instruction that raised it.
///
/// Model mutations and reductions carry no program counter of their own, so
/// they return a [`ModelFault`]; the handler that called them knows the byte
/// offset the diagnostic needs to point at. Because `ModelFault` has no
/// conversion into [`Error`], a handler that skips this does not compile.
fn at_pos(pos: usize) -> impl Fn(ModelFault) -> Error {
    move |fault| fault.at(pos)
}

/// Range-check a model size against [`MAX_ALLOCATION_SIZE`] and narrow it.
///
/// Steps 3 and 4 of the allocator validation order in `spec/xqvm/SPEC.md`,
/// lifted out of [`Vm::allocation_size`] so that every path producing a model
/// size shares one bound. An allocator's operand is not the only such path:
/// `ATLEAST`, `ATLEASTW` and `REDUCE` append variables to a model that
/// already exists, and `EQUALITY` grows one to cover the largest index it was
/// handed.
///
/// The size arrives as an `i64` rather than a `usize` for the same reason the
/// maximum is a literal: `usize` is 32 bits wide on wasm32, where
/// `pallet-xqvm` executes, so a conversion performed before the check would
/// let the executing target decide the answer. That is the divergence
/// QUI-1315 closed for the operand; this is the same check applied to every
/// other size the VM computes.
///
/// # Errors
/// [`Error::InvalidAllocation`] when `size` exceeds [`MAX_ALLOCATION_SIZE`],
/// carrying the size as the `i64` it was computed as.
fn model_size(size: i64, pos: usize) -> Result<usize, Error> {
    if size > MAX_ALLOCATION_SIZE {
        return Err(Error::InvalidAllocation { pos, size });
    }
    usize::try_from(size).map_err(|_| Error::InvalidAllocation { pos, size })
}

/// Append `by` variables to a model, bounded by [`MAX_ALLOCATION_SIZE`].
///
/// `ATLEAST` and `ATLEASTW` append slack variables and `REDUCE` appends one
/// auxiliary variable, each to a model the allocation budget has already been
/// charged for. The budget is not what bounds the sum: it bounds the model in
/// bytes, while the addition itself happens in the executing target's
/// `usize`. [`MAX_ALLOCATION_SIZE`] is `u32::MAX`, which on wasm32 is also
/// `usize::MAX`, so a model sitting at the maximum overflows on the next
/// variable appended -- a panic under overflow checks and a wrap to zero in
/// release -- against a 64-bit host that grows the model and carries on.
///
/// The sum is taken at the charge width, where it cannot overflow on any
/// target, and then put through [`model_size`]. That is what makes the fault
/// identity the same everywhere rather than a property of the machine.
///
/// # Errors
/// [`Error::InvalidAllocation`] when the grown size would exceed
/// [`MAX_ALLOCATION_SIZE`].
fn grow_model(model: &mut XqmxModel, by: usize, pos: usize) -> Result<(), Error> {
    let grown = widen(model.size).saturating_add(widen(by));
    model.size = model_size(i64::try_from(grown).unwrap_or(i64::MAX), pos)?;
    Ok(())
}

/// Convert vector-of-i64 indices to vector-of-usize, validating each is
/// in `[0, model_size)`. Returns the first out-of-range index as
/// [`Error::IndexOutOfBounds`].
fn indices_to_usize(idxs: &[i64], pos: usize, model_size: usize) -> Result<Vec<usize>, Error> {
    idxs.iter()
        .map(|&i| {
            usize::try_from(i)
                .ok()
                .filter(|&u| u < model_size)
                .ok_or(Error::IndexOutOfBounds {
                    pos,
                    index: i,
                    len: model_size,
                })
        })
        .collect()
}

/// Rosenberg degree reduction: replace `x_a·x_b` with auxiliary variable w.
///
/// Allocates w at `model.size`, adds 4 enforcement terms, returns w.
fn expand_reduce(
    model: &mut XqmxModel,
    var_a: usize,
    var_b: usize,
    p_aux: i64,
    pos: usize,
) -> Result<usize, Error> {
    let minus_two_p = checked(p_aux.checked_mul(-2), pos)?;
    let three_p = checked(p_aux.checked_mul(3), pos)?;
    let w = model.size;
    grow_model(model, 1, pos)?;
    model
        .checked_add_quad(var_a, var_b, p_aux)
        .map_err(at_pos(pos))?;
    model
        .checked_add_quad(var_a, w, minus_two_p)
        .map_err(at_pos(pos))?;
    model
        .checked_add_quad(var_b, w, minus_two_p)
        .map_err(at_pos(pos))?;
    model.checked_add_linear(w, three_p).map_err(at_pos(pos))?;
    Ok(w)
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;

    use crate::bytecode::{Instruction, InstructionBuilder, Register};

    use crate::Vm;
    use crate::error::Error;
    use crate::tracer::{NoopTracer, StepState, Tracer};
    use crate::value::RegVal;

    /// Test tracer that records all step states.
    struct RecordingTracer {
        steps: Vec<RecordedStep>,
    }

    #[expect(
        dead_code,
        reason = "struct fields are available for debugging inspections"
    )]
    struct RecordedStep {
        pos: usize,
        step: u64,
        instruction: Instruction,
        stack: Vec<i64>,
        read_regs: Vec<(u8, RegVal)>,
        written_regs: Vec<(u8, RegVal)>,
        loop_depth: usize,
    }

    impl RecordingTracer {
        fn new() -> Self {
            Self { steps: Vec::new() }
        }
    }

    impl Tracer for RecordingTracer {
        type Error = core::convert::Infallible;

        fn on_step(&mut self, state: &StepState<'_>) -> Result<(), Self::Error> {
            self.steps.push(RecordedStep {
                pos: state.pos,
                step: state.step,
                instruction: *state.instruction,
                stack: state.stack.to_vec(),
                read_regs: state.read_regs.to_vec(),
                written_regs: state.written_regs.to_vec(),
                loop_depth: state.loop_depth,
            });
            Ok(())
        }
    }

    /// Tracer that errors on a specific step.
    struct FailingTracer {
        fail_at: u64,
    }

    impl Tracer for FailingTracer {
        type Error = String;

        fn on_step(&mut self, state: &StepState<'_>) -> Result<(), Self::Error> {
            if state.step == self.fail_at {
                Err(format!("intentional failure at step {}", self.fail_at))
            } else {
                Ok(())
            }
        }
    }

    /// Tracer that records nothing and polls every 10 steps, refusing the
    /// `stop_at`-th poll.
    struct PollingTracer {
        polls: u32,
        stop_at: Option<u32>,
    }

    impl Tracer for PollingTracer {
        type Error = String;

        const ENABLED: bool = false;
        const POLL_INTERVAL: u64 = 10;

        fn on_step(&mut self, _state: &StepState<'_>) -> Result<(), Self::Error> {
            unreachable!("ENABLED is false")
        }

        fn poll(&mut self) -> Result<(), Self::Error> {
            self.polls = self.polls.saturating_add(1);
            if Some(self.polls) == self.stop_at {
                Err(format!("stopped at poll {}", self.polls))
            } else {
                Ok(())
            }
        }
    }

    /// `count` `PUSH 1`s, then `HALT`.
    fn pushes(count: usize) -> crate::bytecode::Program {
        let mut b = InstructionBuilder::new();
        for _ in 0..count {
            let _ = b.emit_push(1);
        }
        let _ = b.emit_halt();
        b.build().unwrap()
    }

    #[test]
    fn poll_runs_every_interval_without_tracing() {
        // 35 one-step pushes reach steps 10, 20 and 30; HALT ends the run
        // before a fourth poll could fall due.
        let mut vm = Vm::new();
        let mut tracer = PollingTracer {
            polls: 0,
            stop_at: None,
        };
        vm.run_trace(&mut tracer, &pushes(35)).unwrap();
        assert_eq!(tracer.polls, 3);
        assert_eq!(vm.stack().len(), 35);
    }

    #[test]
    fn poll_error_stops_between_instructions() {
        let mut vm = Vm::new();
        let mut tracer = PollingTracer {
            polls: 0,
            stop_at: Some(2),
        };
        let err = vm.run_trace(&mut tracer, &pushes(35)).unwrap_err();
        // The second poll falls before the 21st push, at offset 40: `PUSH 1`
        // encodes in two bytes. Twenty pushes have run; the 21st has not been
        // charged.
        assert!(
            matches!(&err, Error::TraceFailed { pos: 40, message } if message == "stopped at poll 2"),
            "expected TraceFailed at 40, got {err:?}",
        );
        assert_eq!(vm.stack().len(), 20);
        assert_eq!(vm.instructions(), 20);
        assert_eq!(vm.steps(), 20);
    }

    #[test]
    fn step_limit_below_the_next_poll_still_binds() {
        // A budget of 15 sits between the first poll (step 10) and the
        // second (step 20): the run polls once, then faults at the budget
        // exactly as it would without a polling tracer.
        let mut vm = Vm::new();
        let _ = vm.set_step_limit(15);
        let mut tracer = PollingTracer {
            polls: 0,
            stop_at: None,
        };
        let err = vm.run_trace(&mut tracer, &pushes(35)).unwrap_err();
        assert!(
            matches!(
                err,
                Error::StepLimitExceeded {
                    pos: None,
                    used: 15,
                    limit: 15,
                    ..
                }
            ),
            "expected StepLimitExceeded at 15, got {err:?}",
        );
        assert_eq!(tracer.polls, 1);
        assert_eq!(vm.stack().len(), 15);
    }

    #[test]
    fn zero_poll_interval_never_polls() {
        struct NeverPolled;

        impl Tracer for NeverPolled {
            type Error = core::convert::Infallible;

            const ENABLED: bool = false;

            fn on_step(&mut self, _state: &StepState<'_>) -> Result<(), Self::Error> {
                Ok(())
            }

            fn poll(&mut self) -> Result<(), Self::Error> {
                unreachable!("POLL_INTERVAL defaults to 0")
            }
        }

        let mut vm = Vm::new();
        vm.run_trace(&mut NeverPolled, &pushes(35)).unwrap();
        assert_eq!(vm.stack().len(), 35);
    }

    #[test]
    fn failing_tracer_propagates_error() {
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(1).emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        let mut tracer = FailingTracer { fail_at: 1 };
        let err = vm.run_trace(&mut tracer, &program).unwrap_err();
        assert!(
            matches!(err, Error::TraceFailed { .. }),
            "expected TraceFailed, got {err:?}",
        );
    }

    #[test]
    fn run_delegates_to_run_trace() {
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(3).emit_push(4).emit_add().emit_halt();
        let program = b.build().unwrap();

        let mut vm1 = Vm::new();
        vm1.run(&program).unwrap();

        let mut vm2 = Vm::new();
        vm2.run_trace(&mut NoopTracer, &program).unwrap();

        assert_eq!(vm1.stack(), vm2.stack());
    }

    #[test]
    fn recording_tracer_captures_steps() {
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(3)
            .emit_push(4)
            .emit_add()
            .emit_stow(Register(0))
            .emit_halt();
        let program = b.build().unwrap();

        let mut tracer = RecordingTracer::new();
        let mut vm = Vm::new();
        vm.run_trace(&mut tracer, &program).unwrap();

        assert_eq!(tracer.steps.len(), 5);

        // Step 1: PUSH 3 -> stack=[3], no regs
        let s0 = tracer.steps.first().expect("step 0");
        assert_eq!(s0.step, 1);
        assert_eq!(s0.stack, &[3]);
        assert_eq!(s0.read_regs, []);
        assert_eq!(s0.written_regs, []);

        // Step 2: PUSH 4 -> stack=[3, 4], no regs
        let s1 = tracer.steps.get(1).expect("step 1");
        assert_eq!(s1.stack, &[3, 4]);

        // Step 3: ADD -> stack=[7], no regs
        let s2 = tracer.steps.get(2).expect("step 2");
        assert_eq!(s2.stack, &[7]);

        // Step 4: STOW r0 -> stack=[], writes r0=7
        let s3 = tracer.steps.get(3).expect("step 3");
        assert_eq!(s3.stack, &[] as &[i64]);
        assert_eq!(s3.read_regs, []);
        assert_eq!(s3.written_regs.len(), 1);
        assert_eq!(s3.written_regs.first(), Some(&(0, RegVal::Int(7))));

        // Step 5: HALT -> stack=[]
        let s4 = tracer.steps.get(4).expect("step 4");
        assert_eq!(s4.stack, &[] as &[i64]);
    }

    #[test]
    fn recording_tracer_captures_read_regs() {
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(42)
            .emit_stow(Register(0))
            .emit_load(Register(0))
            .emit_halt();
        let program = b.build().unwrap();

        let mut tracer = RecordingTracer::new();
        let mut vm = Vm::new();
        vm.run_trace(&mut tracer, &program).unwrap();

        // Step 3: LOAD r0 reads r0=42
        let s2 = tracer.steps.get(2).expect("step 2");
        assert_eq!(s2.read_regs.len(), 1);
        assert_eq!(s2.read_regs.first(), Some(&(0, RegVal::Int(42))));
    }

    #[test]
    fn div_floor_negative_dividend() {
        // -7 // 2 = -4 (floor), not -3 (truncating)
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(-7).emit_push(2).emit_div().emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[-4]);
    }

    #[test]
    fn div_floor_negative_divisor() {
        // 7 // -2 = -4 (floor)
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(7).emit_push(-2).emit_div().emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[-4]);
    }

    #[test]
    fn div_floor_both_positive() {
        // 7 // 2 = 3 (unchanged by floor correction)
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(7).emit_push(2).emit_div().emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[3]);
    }

    #[test]
    fn mod_divisor_sign_negative_dividend() {
        // -7 % 2 = 1 (divisor-sign), not -1 (dividend-sign)
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(-7).emit_push(2).emit_modulo().emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[1]);
    }

    #[test]
    fn mod_divisor_sign_negative_divisor() {
        // 7 % -2 = -1 (divisor-sign)
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(7).emit_push(-2).emit_modulo().emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[-1]);
    }

    #[test]
    fn mod_divisor_sign_both_positive() {
        // 7 % 3 = 1 (unchanged)
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(7).emit_push(3).emit_modulo().emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[1]);
    }

    #[test]
    fn load_on_never_set_register_faults() {
        let mut b = InstructionBuilder::new();
        let _ = b.emit_load(Register(5)).emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        let err = vm.run(&program).unwrap_err();
        assert!(
            matches!(err, Error::UnsetRegister { reg: 5, .. }),
            "expected UnsetRegister, got {err:?}"
        );
    }

    #[test]
    fn drop_then_load_faults() {
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(42)
            .emit_stow(Register(0))
            .emit_drop(Register(0))
            .emit_load(Register(0))
            .emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        let err = vm.run(&program).unwrap_err();
        assert!(
            matches!(err, Error::UnsetRegister { reg: 0, .. }),
            "expected UnsetRegister, got {err:?}"
        );
    }

    #[test]
    fn output_on_unset_register_faults() {
        // OUTPUT must fault on an unset register so a missing STOW surfaces
        // as an error rather than silently leaving the slot "never written".
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(0).emit_output(Register(7)).emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        let _ = vm.set_output_slots(1);
        let err = vm.run(&program).unwrap_err();
        assert!(
            matches!(err, Error::UnsetRegister { reg: 7, .. }),
            "expected UnsetRegister, got {err:?}"
        );
    }

    #[test]
    fn stow_then_load_works_after_unset_init() {
        // Register is initially Unset; STOW sets it; LOAD retrieves it.
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(99)
            .emit_stow(Register(3))
            .emit_load(Register(3))
            .emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[99]);
    }

    #[test]
    fn range_count_zero_skips_body() {
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(0)
            .emit_push(0)
            .emit_range()
            .emit_push(99)
            .emit_next()
            .emit_push(42)
            .emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[42]);
    }

    #[test]
    fn range_count_negative_skips_body() {
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(0)
            .emit_push(-3)
            .emit_range()
            .emit_push(99)
            .emit_next()
            .emit_push(42)
            .emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[42]);
    }

    #[test]
    fn range_count_zero_nested_skips() {
        // Outer RANGE has count=0. Its body contains an inner RANGE(count=3)/NEXT.
        // The skip-forward scan must track nesting depth to find the outer NEXT.
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(0)
            .emit_push(0)
            .emit_range() // outer: count=0, should skip to outer NEXT
            .emit_push(0)
            .emit_push(3)
            .emit_range() // inner: count=3
            .emit_push(99)
            .emit_next() // inner NEXT
            .emit_next() // outer NEXT
            .emit_push(42)
            .emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(vm.stack(), &[42]);
    }

    #[test]
    fn range_count_one_executes_body_once() {
        // Boundary: count=1 must execute the body exactly once.
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(0)
            .emit_push(0)
            .emit_stow(Register(0)) // r0 = 0 (counter)
            .emit_push(5) // start
            .emit_push(1) // count = 1
            .emit_range()
            .emit_load(Register(0))
            .emit_inc()
            .emit_stow(Register(0)) // r0 += 1
            .emit_next()
            .emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(*vm.reg(Register(0)), RegVal::Int(1));
    }

    #[test]
    fn range_positive_nested_still_works() {
        // Both loops have positive counts; verify nesting is unaffected.
        // outer: count=2, inner: count=3 -> body runs 6 times total.
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(0)
            .emit_stow(Register(0)) // r0 = 0 (counter)
            .emit_push(0)
            .emit_push(2)
            .emit_range() // outer
            .emit_push(0)
            .emit_push(3)
            .emit_range() // inner
            .emit_load(Register(0))
            .emit_inc()
            .emit_stow(Register(0))
            .emit_next() // inner NEXT
            .emit_next() // outer NEXT
            .emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        vm.run(&program).unwrap();
        assert_eq!(*vm.reg(Register(0)), RegVal::Int(6));
    }

    #[test]
    fn range_count_zero_unmatched_faults() {
        // RANGE with count=0 and no matching NEXT must fault.
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(0).emit_push(0).emit_range().emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        let err = vm.run(&program).unwrap_err();
        assert!(
            matches!(err, Error::UnmatchedLoop { .. }),
            "expected UnmatchedLoop, got {err:?}"
        );
    }

    #[test]
    fn idx_triu_raises_when_the_row_term_overflows() {
        // j = 3 gives a triangular term of 3*(3-1)/2 = 3, which leaves the
        // range when added to i = i64::MAX. Index math raises like any other
        // overflowing operation rather than producing a wrapped index.
        let mut b = InstructionBuilder::new();
        let _ = b
            .emit_push(i64::MAX)
            .emit_push(3)
            .emit_idx_triu()
            .emit_halt();
        let program = b.build().unwrap();
        let mut vm = Vm::new();
        let err = vm.run(&program).unwrap_err();
        assert!(
            matches!(err, Error::ArithmeticOverflow { .. }),
            "expected ArithmeticOverflow, got {err:?}"
        );
    }

    /// Emit `PUSH 4 / BSMX r0 / PUSH 0 / PUSH 1` plus the named quadratic
    /// opcode (and its value operand, where it takes one).
    fn quad_on_a_sample(op: &str) -> crate::Program {
        let r = Register(0);
        let mut b = InstructionBuilder::new();
        let _ = b.emit_push(4).emit_bsmx(r).emit_push(0).emit_push(1);
        let _ = match op {
            "SETQUAD" => b.emit_push(5).emit_set_quad(r),
            "ADDQUAD" => b.emit_push(5).emit_add_quad(r),
            _ => b.emit_get_quad(r),
        };
        let _ = b.emit_halt();
        b.build().unwrap()
    }

    /// The quadratic trio requires a model: a sample carries no quadratic
    /// storage (QUI-1160).
    ///
    /// The budget half is the QUI-1178 failure class: if the charge ran
    /// before the register was discriminated *and* were sized from the
    /// sample's real extent, a tight budget would turn this into
    /// `MemoryLimitExceeded` instead of `TypeMismatch`. `charge_coefficient`
    /// is model-gated, so the identity must survive a budget with no
    /// headroom past the `BSMX` allocation itself.
    #[test]
    fn quadratic_opcodes_reject_a_sample_at_any_budget() {
        for op in ["SETQUAD", "ADDQUAD", "GETQUAD"] {
            let program = quad_on_a_sample(op);

            // The smallest budget that still pays for `BSMX 4`, so the opcode
            // itself runs with exactly zero headroom.
            let floor = (1..=1024u64)
                .find(|n| {
                    let mut probe = Vm::new();
                    let _ = probe.set_memory_limit(*n);
                    !matches!(probe.run(&program), Err(Error::MemoryLimitExceeded { .. }))
                })
                .expect("BSMX 4 must fit in 1 KiB");

            for budget in [floor, u64::MAX] {
                let mut vm = Vm::new();
                let _ = vm.set_memory_limit(budget);
                let err = vm.run(&program).unwrap_err();
                assert!(
                    matches!(
                        err,
                        Error::RegisterType {
                            reg: 0,
                            expected: "model",
                            got: "sample"
                        }
                    ),
                    "{op} at budget {budget}: expected RegisterType model/sample, got {err:?}"
                );
            }
        }
    }

    /// A charge that lands exactly on `u64::MAX` is admitted at the largest
    /// limit, and the next one, which would carry the counter past it, is
    /// refused rather than clamped (QUI-1342). No program can reach the
    /// ceiling in a test's lifetime, so the counter is set directly.
    #[test]
    fn step_counter_refuses_rather_than_saturates_at_its_ceiling() {
        let mut vm = Vm::new();
        let _ = vm.set_unlimited_steps();
        vm.steps = u64::MAX - 1;

        let err = vm.charge_steps(7, 2).unwrap_err();
        assert!(
            matches!(
                err,
                Error::StepLimitExceeded {
                    pos: Some(7),
                    requested: 2,
                    used,
                    limit: u64::MAX,
                } if used == u64::MAX - 1
            ),
            "expected StepLimitExceeded at the counter's ceiling, got {err:?}"
        );
        assert_eq!(vm.steps(), u64::MAX - 1, "a refused charge must not land");

        vm.charge_steps(7, 1)
            .expect("a charge onto u64::MAX fits the counter");
        assert_eq!(vm.steps(), u64::MAX);

        let err = vm.charge_steps_base().unwrap_err();
        assert!(
            matches!(
                err,
                Error::StepLimitExceeded {
                    pos: None,
                    used: u64::MAX,
                    limit: u64::MAX,
                    ..
                }
            ),
            "expected the base charge to be refused at u64::MAX, got {err:?}"
        );
        assert_eq!(vm.steps(), u64::MAX);
    }

    /// The largest charge a cost formula can produce is `u64::MAX` (every
    /// formula saturates). It is affordable from an empty counter and from
    /// no other state, so one base step before it is enough to be refused.
    #[test]
    fn a_saturated_charge_is_refused_once_any_step_is_spent() {
        let mut vm = Vm::new();
        let _ = vm.set_unlimited_steps();
        vm.charge_steps(0, u64::MAX)
            .expect("u64::MAX fits an empty counter");
        assert_eq!(vm.steps(), u64::MAX);

        let mut vm = Vm::new();
        let _ = vm.set_unlimited_steps();
        vm.charge_steps_base().expect("one base step fits");
        assert!(matches!(
            vm.charge_steps(0, u64::MAX),
            Err(Error::StepLimitExceeded { used: 1, .. })
        ));
        assert_eq!(vm.steps(), 1);
    }

    mod grid_lines {
        use super::Vec;
        use crate::error::Error;
        use crate::vm::GridShape;

        /// A 2x3 grid, deliberately non-square: an index checked against the
        /// wrong axis, or cells addressed with the wrong stride, gives a
        /// different answer here and the same one on a square grid.
        const SHAPE: GridShape = GridShape {
            rows: 2,
            cols: 3,
            size: 6,
        };

        #[test]
        fn a_row_runs_along_adjacent_cells() {
            let cells: Vec<usize> = SHAPE.row(0, 1).expect("row 1").cells().collect();
            assert_eq!(cells, [3, 4, 5]);
        }

        #[test]
        fn a_column_runs_down_one_cell_per_row() {
            let cells: Vec<usize> = SHAPE.column(0, 2).expect("column 2").cells().collect();
            assert_eq!(cells, [2, 5]);
        }

        #[test]
        fn a_row_index_is_checked_against_the_row_count() {
            // Row 2 is inside the column count, so it passes if checked
            // against the wrong axis.
            let err = SHAPE.row(7, 2).map(|_| ()).expect_err("row 2 of 2");
            assert!(
                matches!(
                    err,
                    Error::IndexOutOfBounds {
                        pos: 7,
                        index: 2,
                        len: 2
                    }
                ),
                "got {err:?}"
            );
        }

        #[test]
        fn a_column_index_is_checked_against_the_column_count() {
            assert!(SHAPE.column(0, 2).is_ok());
            let err = SHAPE.column(7, 3).map(|_| ()).expect_err("column 3 of 3");
            assert!(
                matches!(
                    err,
                    Error::IndexOutOfBounds {
                        pos: 7,
                        index: 3,
                        len: 3
                    }
                ),
                "got {err:?}"
            );
        }

        #[test]
        fn a_negative_index_is_out_of_bounds() {
            let err = SHAPE.row(0, -1).map(|_| ()).expect_err("row -1");
            assert!(
                matches!(err, Error::IndexOutOfBounds { index: -1, .. }),
                "got {err:?}"
            );
        }

        #[test]
        fn an_unfit_grid_is_rejected_before_the_index() {
            // Ungridded, and a grid larger than the register, both raise the
            // grid error even for an index that would be in range.
            for shape in [
                GridShape {
                    rows: 0,
                    cols: 0,
                    size: 6,
                },
                GridShape {
                    rows: 1 << 62,
                    cols: 8,
                    size: 6,
                },
            ] {
                for line in [shape.row(3, 0), shape.column(3, 0)] {
                    let err = line.map(|_| ()).expect_err("unfit grid");
                    assert!(
                        matches!(err, Error::InvalidGridDimensions { pos: 3, .. }),
                        "got {err:?}"
                    );
                }
            }
        }
    }
}
