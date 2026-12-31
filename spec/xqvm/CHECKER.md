# XQVM Bytecode Checker

A bytecode checker validates a program's structure before execution: every
instruction decodes, every jump names a defined `TARGET`, and every loop is
opened and closed in order. It runs in one linear pass over the instruction
bytes, enabling early rejection at load time or at the blockchain submission
boundary.

The Rust implementation is `xqvm::checker` (exposed via `xqffi.checker` and
`xquad.checker` Python bindings).

---

## Architecture

Checking is structured as composable [`Phase`] implementations. Each phase
performs one focused pass over a [`Program`] and maps failures to a
[`CheckerError`]. A [`Checker`] runs phases sequentially, stopping at the
first failure.

The checker reads the shape of the bytecode only. It does not follow control
flow or track values, so it says nothing about what a register holds when an
instruction reads it, how deep the stack is, or what a run will cost. Those
are enforced by the VM as the program runs: `UnsetRegister`,
`RegisterType`, `StackUnderflow`, `StackOverflow`, `StepLimitExceeded` (see
`spec/xqvm/METERING.md`), `MemoryLimitExceeded` and the other runtime
faults in `SPEC.md`. A program that passes the check can raise any of them.

The `scan` function is the shared kernel: it makes one linear pass over the
instruction bytes, builds the jump table, and returns the first structural,
jump-target, or loop-nesting violation. `Program::new` calls it to populate
the jump table (ignoring any error); `Checker::default` calls it once per
invocation rather than three separate stream passes.

### Default pipeline (`Checker::default`)

| Order | Phase | Struct | What it checks |
|-------|-------|--------|----------------|
| 1a | Structural | `StructuralPhase` | Truncated bytes, unknown opcodes |
| 1b | Jump target | `JumpTargetPhase` | Jump label >= target count |
| 1c | Loop nesting | `LoopNestingPhase` | Loop open/close balance, loop-context reads |
| 1d | Jump span | `JumpSpanPhase` | Jump target in a different loop body from the jump |

Phases 1a--1c share the `scan` kernel and run as one combined pass; 1d is a
second lexical pass over the same bytes. Custom pipelines are supported via
`Checker::new().with_phase(p)`.

---

## Phase 1 -- Structural, Jump-Target, Loop-Nesting, Jump-Span

### 1a: Structural

Every byte in the instruction stream must decode to a known opcode with the
correct number of operand bytes. Unrecognised opcode bytes and truncated operand
sequences are rejected immediately.

Errors: `TruncatedInstruction`, `BadOpcode`.

### 1b: Jump target

Every `JUMP1`, `JUMPI1`, `JUMP2`, and `JUMPI2` instruction must reference a
label id that is present in the jump table (i.e., a `TARGET` with that
sequential id exists in the program). Label ids are assigned sequentially in
program order during the `TARGET` pre-scan; any label id >= target count is
invalid.

Error: `UndefinedJumpTarget`.

### 1c: Loop nesting

`RANGE` and `ITER` instructions each open a loop frame; `NEXT` closes one. The
checker tracks nesting depth and rejects:

- `NEXT`, `LVAL`, or `LIDX` reached with no open loop frame.
- Any loop frame still open at the end of the program, reported at the byte
  offset of the outermost unmatched opener.

Errors: `NoActiveLoop`, `UnmatchedLoop`.

### 1d: Jump span

Every program position has a *body*: the innermost lexical loop body that
encloses it, by `RANGE`/`ITER`..`NEXT` pairing. A `RANGE` or `ITER`
instruction belongs to the *enclosing* body; its matching `NEXT` belongs to
the *inner* body it closes. A `JUMP1`, `JUMPI1`, `JUMP2`, or `JUMPI2` whose
target lies in a different body from the jump itself is rejected -- whether
it jumps into a loop, out of one, or into a sibling loop.

Why this is enough: with no cross-body jumps, the runtime loop stack equals
the lexical nesting at every pc (a skipped loop resynchronizes by a lexical
scan), so a jump that stays within one body cannot change the active loop
set between source and target. A cross-body jump would let the VM carry a
loop stack the lexical structure does not predict, so the nesting that 1c
establishes in program order would no longer hold as the program runs. The
rule deliberately also rejects break/continue style
exits; the toolchain (`xqcp`) never emits them as raw cross-body jumps, and
its "if inside a loop" and "loop inside an if" output stays within one body.
Reachability is not consulted.

The phase runs as its own lexical pass after the combined Phase 1 scan.
Its memory is proportional to the number of loop boundaries and jumps, not
to the number of instructions.

Error: `JumpAcrossLoopBoundary` (carries the jump's and the target's byte
offsets).

---

## Error Variants

| Variant | Phase | Description |
|---------|-------|-------------|
| `TruncatedInstruction` | 1a | Instruction stream ends mid-operand |
| `BadOpcode` | 1a | Opcode byte does not map to a known instruction |
| `UndefinedJumpTarget` | 1b | Jump references label id >= target count |
| `NoActiveLoop` | 1c | `NEXT`, `LVAL`, or `LIDX` with no open loop frame |
| `UnmatchedLoop` | 1c | Loop frame still open at end of program |
| `JumpAcrossLoopBoundary` | 1d | Jump target lies in a different loop body from the jump |

Every variant carries the byte offset of the offending instruction.
