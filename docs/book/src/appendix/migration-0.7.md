# Migrating from 0.6 to 0.7

v0.7.0 is a breaking release because XQVM charges more steps for single reads
and writes. No opcode, bytecode format or Python API changes, and every
program 0.6 accepts is still accepted. What can change is whether a run fits
its step limit, and the signature of one Rust function. On the Python side,
upgrade `xquad`. On the Rust side, move `xqvm` and `xqasm` to 0.7 together.

## Step Charges

Each instruction below is now charged at least what it costs on the
validator's reference machine. 0.6 charged most of them one step whatever the
read or write cost.

| Instruction | Steps in 0.6 | Steps in 0.7 |
|---|---:|---:|
| `GETLINE` on a model, `GETQUAD` | 1 | 6 |
| `VECGET`, `GETLINE` on a sample | 1 | 2 |
| `VECSET`, `SETLINE` or `ADDLINE` on a sample | 1 | 3 |
| `ROWSUM`, `COLSUM`, `ROWFIND` or `COLFIND` over one cell of a model | 4 | 6 |

Every other charge is unchanged. A scan of a model over two or more cells
already cost at least 6 steps, scans of a sample are unchanged, and `ENERGY`
charges the same total as before. The full schedule, with the measurements
behind it, is in
[`spec/xqvm/METERING.md`](https://gitlab.com/quip.network/xquad/-/blob/main/spec/xqvm/METERING.md).

A program that ran close to its step limit can now stop with
`StepLimitExceeded`. If you set a limit with `Session.set_step_limit`,
`Vm::set_step_limit` or `xquad vm run --step-limit`, raise it by the extra
steps your program's reads and writes now cost (see [Step
limits](../running/#step-limits)). The default limit, 10,000,000 steps, is
unchanged.

These instructions are charged after their operands are popped and before
the register's kind, the index or the sample's domain is checked. Under a
tight limit, a run that 0.6 stopped with `IndexOutOfBounds` or
`SampleOutOfDomain` can now stop with `StepLimitExceeded` instead. Code that
matches on the fault should accept either.

## `model_eval_steps` Takes Three Arguments

`xqvm::metering::model_eval_steps`, the charge for `ENERGY`, counts linear and
quadratic terms separately:

| 0.6 | 0.7 |
|---|---|
| `model_eval_steps(sample_len, terms)` | `model_eval_steps(sample_len, linear, quadratic)` |

Pass the model's nonzero linear and quadratic coefficient counts. For any
model the result equals 0.6's with `terms = linear + quadratic`.

`xqvm::metering` also gains five public constants for the new charges:
`MODEL_LOOKUP_STEPS`, `MODEL_QUAD_LOOKUP_STEPS`, `VEC_LOOKUP_STEPS`,
`VEC_WRITE_STEPS` and `MODEL_QUAD_TERM_STEPS`. An embedder that derives a step
bound from the metering constants should derive it again from 0.7's.

## Deprecated Names

The names that 0.4 deprecated still work in 0.7 and still warn. Their removal
moved to v0.8.0, and the warnings now name that release. The [Deprecated
APIs](../solving/quip-network.md#deprecated-apis) table lists each one with
its replacement.
