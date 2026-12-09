# XQVM Step Metering

## What a Step Is

A step is a unit of metered execution cost, not an instruction. Every
program dispatches exactly as many instructions as its control flow visits,
but a program that dispatches few instructions can still do a large amount
of work if those instructions touch data the program itself built --
evaluating a model with a million coefficients, expanding a constraint over
a thousand indices, copying a model out of a register. Step metering exists
so that the cost an embedder charges (`WeightPerStep × steps`, per the
Substrate pallet) tracks the work done, not the instruction count.

Dispatching any instruction costs at least one step, and no operation is
charged fewer steps than it costs. The constants were calibrated in two
units:

- The older constants -- `BASE_STEPS`, `COEFF_WRITE_STEPS`,
  `MODEL_TERM_STEPS`, `GRID_CELL_STEPS`, `SAMPLE_COPY_STEPS` and
  `ELEMENT_COPY_STEPS` -- are ratios to one `NOP` dispatch, 3.137 ns on
  the machine that measured them.
- The newer ones -- `MODEL_LOOKUP_STEPS`, `MODEL_QUAD_LOOKUP_STEPS`,
  `VEC_LOOKUP_STEPS`, `VEC_WRITE_STEPS` and `MODEL_QUAD_TERM_STEPS` -- are
  calibrated against the runtime's per-step price, 29.50 ns on the
  validator's reference machine.

The runtime's 29.50 ns is about nine times the 3.137 ns `NOP`, so in the
newer unit the older constants are expected to overcharge. Only
`GRID_CELL_STEPS` was re-measured on the reference machine, and it holds at
3; the others are not recalibrated here. [How the constants were
measured](#how-the-constants-were-measured) gives both derivations. The
unit counts in this document are what is normative; neither nanosecond
figure is.

Every instruction charges [`BASE_STEPS`](#the-constants) before dispatch.
Opcodes whose work scales with program-controlled data -- the length of a
vector, the size of a model, the number of indices in a constraint -- or
whose single access costs more than a dispatch -- a model lookup, an indexed
vec or sample access -- charge additional units *before* doing that work,
following the same discipline as the byte budget described in
`spec/xqvm/SPEC.md` (Runtime Limits): a program that cannot pay for the work
does none of it. Where each charge falls among an instruction's other
faults -- the base charge first, the additional charge after the operand
pops and the allocation charge -- is [SPEC.md](SPEC.md#allocation-budget)'s
error-precedence rule.

## The Step Counter

The step counter is an unsigned 64-bit integer: it holds every count from
`0` to `2^64 - 1` and no other. A charge is admitted only if the counter
plus the charge is representable *and* does not exceed the step limit.
A charge that would carry the counter past `2^64 - 1` raises
`StepLimitExceeded` whatever the limit, exactly as one that would carry it
past the limit does, and the counter keeps the value it had before the
charge. The counter never wraps and never saturates, so the count a run
reports is always the count it spent.

The rule is forced rather than chosen. A limit is itself at most
`2^64 - 1`, so a count past that exceeds every limit a host can set. An
unbounded budget is a limit of `2^64 - 1` -- the counter's own ceiling.
The allocation budget refuses a cost past its own integer width for the
same reason (`spec/xqvm/SPEC.md`, Allocation budget). The alternative,
clamping the total at `2^64 - 1`, admits the charge at a limit of
`2^64 - 1`, because the clamped total does not exceed it; the budget would
stop refusing exactly where the charge is largest.

One consequence is that the saturated charge the [formulas](#the-formulas)
produce is always refused. Every instruction pays `BASE_STEPS` before its
additional charge, so the counter is at least `1` when an additional
charge is tested, and `1 + (2^64 - 1)` is not representable.

## The Constants

The eleven constants below live in `xqvm/src/metering.rs`.
`xqvm/tests/metering_spec.rs` checks them against this table, name for name
and value for value. Changing a value here is a breaking change to
observable behaviour and must be made in both places at once.

| Constant | Value | Meaning |
|----------|-------|---------|
| `BASE_STEPS` | 1 | One instruction dispatch. |
| `COEFF_WRITE_STEPS` | 13 | One coefficient written into a model's sparse map. |
| `MODEL_TERM_STEPS` | 1 | One model term accumulated into an energy. |
| `GRID_CELL_STEPS` | 3 | One cell of a grid's linear surface read by a row or column scan. |
| `MODEL_LOOKUP_STEPS` | 5 | One linear coefficient read from a model by `GETLINE`, on top of `BASE_STEPS`. |
| `MODEL_QUAD_LOOKUP_STEPS` | 5 | One quadratic coefficient read from a model by `GETQUAD`, on top of `BASE_STEPS`. |
| `VEC_LOOKUP_STEPS` | 1 | One indexed read of a vec (`VECGET`) or of a sample's assignment (`GETLINE`), on top of `BASE_STEPS`. |
| `VEC_WRITE_STEPS` | 2 | One indexed write into a vec (`VECSET`) or a sample's assignment (`SETLINE`, `ADDLINE`), on top of `BASE_STEPS`. |
| `MODEL_QUAD_TERM_STEPS` | 1 | One quadratic model term accumulated into an energy. |
| `SAMPLE_COPY_STEPS` | 1 | One sample element written by a sample allocator, or counted by `ENERGY`'s conservative per-element charge. |
| `ELEMENT_COPY_STEPS` | 1 | One `i64` copied out of a vec. |

### How the constants were measured

The constants are calibrated against wall-clock measurements of the native
Rust VM, not chosen a priori. The older constants are calibrated as
follows; the newer ones, against the runtime's per-step price, are
described after them. `xqvm/examples/metering_calibration.rs` runs each
operation under test opposite a paired baseline that isolates it from
everything the surrounding program also pays for (PUSH operands, dispatch
overhead, setup), takes the median of 11 independent trials, and reports
the ratio to `NOP`'s per-dispatch cost. Each constant is that ratio rounded up
to the nearest integer, floored at 1 -- rounding down would let an operation
be metered for less than it costs, which is the underpricing this metering
exists to close.

The canonical calibration run:

| Quantity | Measured ns (median) | Ratio to `NOP` | Rounded constant |
|----------|----------------------:|----------------:|-------------------|
| `nop_ns` | 3.137 | 1.00 | (the unit itself) |
| `coeff_write_ns` | 28.159 | 8.98 | 9 |
| `coeff_rmw_ns` | 40.017 | 12.75 | 13 |
| | | | `COEFF_WRITE_STEPS = max(9, 13) = 13` |
| `energy_term_ns` | 1.434 | 0.46 | `MODEL_TERM_STEPS = 1` |
| `grid_cell_ns` | 7.049 | 2.25 | `GRID_CELL_STEPS = 3` |
| `element_copy_ns` | 0.003 | 0.00 | `ELEMENT_COPY_STEPS = 1` (`SAMPLE_COPY_STEPS` shares this measurement) |

`GRID_CELL_STEPS` is measured over a *model* grid, whose cells are sparse-map
lookups, rather than a sample grid, whose cells are vec indices. `ROWSUM`,
`COLSUM`, `ROWFIND` and `COLFIND` accept either surface, and pricing the
cheaper one would underprice the dearer. The measured row is fully
populated so that every lookup hits: a scan over a sparse row can
short-circuit on misses, and calibrating against that would price the scan
below what a program that populates its grid actually costs.

`MODEL_LOOKUP_STEPS`, `MODEL_QUAD_LOOKUP_STEPS`, `VEC_LOOKUP_STEPS`,
`VEC_WRITE_STEPS` and `MODEL_QUAD_TERM_STEPS` are calibrated differently,
against the embedder's per-step price rather than `NOP`. Each
opcode is priced as the worst a program can make it over a structure just
under the validator's 1 MiB calibration budget, not the VM's 1 GiB default
memory limit: a read as a dependent chain, each read's result the next
read's index, so every read waits for the last and nothing overlaps or
prefetches it; a write at scattered independent indices; an `ENERGY`
quadratic term over a model whose terms' reads scatter across the sample.
The validator measures one benchmark per shape on its reference machine
(`quip-validator@0cc95c2`), takes out the link's other opcodes and its
program load (each of the link's instructions at the per-byte price), and
charges `ceil(1.25 * measured_ns / 29.504)` steps in all, 25% headroom at
the runtime's per-step price of 29.50 ns. On top of the rule, a cache margin
for validators whose L3 or memory is slower than the reference machine's:
- a one-line read of a vec or a sample's assignment charges at least 2
  steps in all, which lifts `VEC_LOOKUP_STEPS` from 0 to 1;
- a descent of a model's `BTreeMap` (`GETLINE`, `GETQUAD` on a model)
  charges one step above the rule. A model's tree at that budget is about
  0.7 MiB, past even the reference machine's 512 KiB L2, so its four to six
  dependent cache lines a lookup already come from L3 or memory there, and
  a validator whose L3 or memory is slower pays more for each; at the rule
  alone `GETLINE` would keep only 48 ns of headroom.

`GETQUAD`'s 6 has a second reason: the rule's 4.895 steps sit 2% inside
5, and its benchmark under-represents it -- its `PUSH` is credited at a
bare step, its keys resolve on their first component, and its model holds
16,379 pairs of the 21,845 the budget allows.

The table gives each operation's measured cost, the total the rule gives
it, and the total it is charged, `BASE_STEPS` included. The two differ
where the cache margin adds a step, and for `VECSET` and a sample
`SETLINE`, which share `VEC_WRITE_STEPS` with the dearest write,
`ADDLINE` on a sample.

| Operation | Measured | Rule | Charged | Constant |
|-----------|---------:|-----:|--------:|----------|
| `GETLINE` on a model | 99.2 ns | 5 | 6 | `MODEL_LOOKUP_STEPS = 5` |
| `GETQUAD` | 115.5 ns | 5 | 6 | `MODEL_QUAD_LOOKUP_STEPS = 5` |
| `VECGET` | 21.5 ns | 1 | 2 | `VEC_LOOKUP_STEPS = 1` |
| `GETLINE` on a sample | 21.8 ns | 1 | 2 | `VEC_LOOKUP_STEPS = 1` |
| `VECSET` | 37.8 ns | 2 | 3 | `VEC_WRITE_STEPS = 2` |
| `SETLINE` on a sample | 44.8 ns | 2 | 3 | `VEC_WRITE_STEPS = 2` |
| `ADDLINE` on a sample | 51.3 ns | 3 | 3 | `VEC_WRITE_STEPS = 2` (the dearest write) |
| `ENERGY` quadratic term | 14.1 to 14.5 ns | 1 | 1 | `MODEL_QUAD_TERM_STEPS = 1` |

The grid scans keep `GRID_CELL_STEPS = 3` a cell, measured on the same
machine at 61.5 and 66.6 ns a cell (strides of 11 and 144 keys), 3 steps by
the same rule: a scan's lookups are independent, so the CPU overlaps their
misses. A one-cell scan has nothing to overlap with: a model resized to one
column makes every `ROWSUM` a single descent whose result can index the
next, the dependent chain `GETLINE` is priced for. A scan of a model is
therefore charged at least `MODEL_LOOKUP_STEPS`, which only a one-cell scan
reaches, since two cells already cost 6.

`COEFF_WRITE_STEPS` prices two distinct operations and is the maximum of the
two: `coeff_write_ns` measures the insert-only write (`SETLINE`, `SETQUAD`)
and `coeff_rmw_ns` the read-modify-write one (`ADDLINE`, `ADDQUAD`, and every
constraint expansion, which look the entry up before inserting it). Taking
the maximum keeps the constant from being cheaper than either operation it
stands for -- and the read-modify-write path is where the coefficient-write
volume actually is, since `ONEHOTR`, `ONEHOTC`, `EQUALITY`, `ATLEAST`,
`ATLEASTW` and `REDUCE` all write through it.

These are native, single-machine measurements offered as the derivation of
the constants above, not a normative performance guarantee: a conforming
implementation must charge these unit counts, not reproduce these
nanosecond figures.

## The Per-Opcode Cost Table

Every opcode charges `BASE_STEPS` for its own dispatch. The table below
lists the *additional* charge an opcode adds on top of that base cost, and
the point in its execution at which the charge lands -- always before the
work it prices, and ordered against the instruction's faults by
[SPEC.md](SPEC.md#allocation-budget)'s error-precedence rule.

| Opcode | Additional charge | Count expression |
|--------|--------------------|-------------------|
| `LVAL` | Cost of copying the current loop value, when it is an XQMX element | [`value_copy_steps`](#value_copy_steps) of the element |
| `ITER` (`vec<int>` source) | One `ELEMENT_COPY_STEPS` per element copied into the loop frame | `range.len() * ELEMENT_COPY_STEPS` |
| `ITER` (`vec<xqmx>` source) | Cost of copying every element in the sliced range | sum of [`value_copy_steps`](#value_copy_steps) over the slice |
| `INPUT` | Cost of copying the calldata value, when it is a model or a vec | [`value_copy_steps`](#value_copy_steps) of the calldata value |
| `OUTPUT` | Cost of copying the register value, when it is a model or a vec | [`value_copy_steps`](#value_copy_steps) of the register value |
| `BSMX` | One `SAMPLE_COPY_STEPS` per sample element allocated | `size * SAMPLE_COPY_STEPS` |
| `SSMX` | One `SAMPLE_COPY_STEPS` per sample element allocated | `size * SAMPLE_COPY_STEPS` |
| `XSMX` | One `SAMPLE_COPY_STEPS` per sample element allocated | `size * SAMPLE_COPY_STEPS` |
| `SLACK` | Two `ELEMENT_COPY_STEPS` per entry appended | `entries * 2 * ELEMENT_COPY_STEPS` |
| `GETLINE` | One `MODEL_LOOKUP_STEPS` on a model register, one `VEC_LOOKUP_STEPS` on a sample register | `MODEL_LOOKUP_STEPS` or `VEC_LOOKUP_STEPS` |
| `GETQUAD` | One `MODEL_QUAD_LOOKUP_STEPS` (the register must be a model) | `MODEL_QUAD_LOOKUP_STEPS` |
| `VECGET` | One `VEC_LOOKUP_STEPS` on a `vec<int>` register | `VEC_LOOKUP_STEPS` |
| `SETLINE` | One `COEFF_WRITE_STEPS` on a model target, one `VEC_WRITE_STEPS` on a sample target | `COEFF_WRITE_STEPS` or `VEC_WRITE_STEPS` |
| `ADDLINE` | One `COEFF_WRITE_STEPS` on a model target, one `VEC_WRITE_STEPS` on a sample target | `COEFF_WRITE_STEPS` or `VEC_WRITE_STEPS` |
| `VECSET` | One `VEC_WRITE_STEPS` on a `vec<int>` register | `VEC_WRITE_STEPS` |
| `SETQUAD` | One `COEFF_WRITE_STEPS`, model targets only | `COEFF_WRITE_STEPS` |
| `ADDQUAD` | One `COEFF_WRITE_STEPS`, model targets only | `COEFF_WRITE_STEPS` |
| `ROWSUM` | One `GRID_CELL_STEPS` per cell of the row it scans, and on a model at least `MODEL_LOOKUP_STEPS` | `max(cols * GRID_CELL_STEPS, MODEL_LOOKUP_STEPS)` on a model, `cols * GRID_CELL_STEPS` on a sample |
| `COLSUM` | One `GRID_CELL_STEPS` per cell of the column it scans, and on a model at least `MODEL_LOOKUP_STEPS` | `max(rows * GRID_CELL_STEPS, MODEL_LOOKUP_STEPS)` on a model, `rows * GRID_CELL_STEPS` on a sample |
| `ROWFIND` | One `GRID_CELL_STEPS` per cell of the row it scans, and on a model at least `MODEL_LOOKUP_STEPS` | `max(cols * GRID_CELL_STEPS, MODEL_LOOKUP_STEPS)` on a model, `cols * GRID_CELL_STEPS` on a sample |
| `COLFIND` | One `GRID_CELL_STEPS` per cell of the column it scans, and on a model at least `MODEL_LOOKUP_STEPS` | `max(rows * GRID_CELL_STEPS, MODEL_LOOKUP_STEPS)` on a model, `rows * GRID_CELL_STEPS` on a sample |
| `ONEHOTR` | Worst-case cost of the equality expansion over the row's indices; `cols` is read from a model register and is 0 otherwise ([SPEC.md](SPEC.md#allocation-budget)) | [`equality_expansion_steps`](#equality_expansion_steps)`(cols)` |
| `ONEHOTC` | Worst-case cost of the equality expansion over the column's indices; `rows` is read from a model register and is 0 otherwise ([SPEC.md](SPEC.md#allocation-budget)) | [`equality_expansion_steps`](#equality_expansion_steps)`(rows)` |
| `EQUALITY` | Worst-case cost of the equality expansion | [`equality_expansion_steps`](#equality_expansion_steps)`(len(indices))` |
| `ATLEAST` | Worst-case cost of the equality expansion over the original and slack indices | [`equality_expansion_steps`](#equality_expansion_steps)`(n + num_slacks)` |
| `ATLEASTW` | Worst-case cost of the equality expansion over the original and slack indices | [`equality_expansion_steps`](#equality_expansion_steps)`(n + num_slacks)` |
| `EXCLUDE` | One `COEFF_WRITE_STEPS` for the quadratic term it writes | `COEFF_WRITE_STEPS` |
| `IMPLIES` | Two `COEFF_WRITE_STEPS`, for the linear and the quadratic term it writes | `2 * COEFF_WRITE_STEPS` |
| `REDUCE` | Four `COEFF_WRITE_STEPS`, for the three quadratic and one linear term the Rosenberg reduction writes | `4 * COEFF_WRITE_STEPS` |
| `ENERGY` | A conservative charge per sample element, plus the cost of accumulating every model term | [`model_eval_steps`](#model_eval_steps)`(sample_len, linear, quadratic)` |
| `RANGE` (empty loop) | One `BASE_STEPS` per instruction the skip scan consumes | `skipped * BASE_STEPS` |
| `ITER` (empty slice) | One `BASE_STEPS` per instruction the skip scan consumes | `skipped * BASE_STEPS` |

`GETLINE`, `GETQUAD`, `VECGET`, `VECSET`, and `SETLINE` and `ADDLINE` on a
sample charge their lookup or write after their operand pops and before
their type, index and domain checks: the general place of a formula step
charge in [SPEC.md](SPEC.md#allocation-budget)'s error-precedence rule,
since the charge is sized from no operand value and has nothing to validate
first. A step budget that cannot pay it raises `StepLimitExceeded`, even
where the index is out of range or the value written to a sample is outside
its domain. Which charge applies depends on the register's kind, which the
instruction reads without validating it: `GETLINE` charges on a model or a
sample, `GETQUAD` on a model, `VECGET` and `VECSET` on a `vec<int>`, and
`SETLINE` and `ADDLINE` on a sample, each at its row above. A register of
any other kind is charged nothing beyond `BASE_STEPS`, and the instruction
raises the type fault it raised before these charges existed. `SETLINE` and
`ADDLINE` on a model keep their coefficient-write charge, paid after the
allocation charge for the entry.

The four grid scans charge *after* validating their operand and *before*
walking the grid, because the row or column they validate is what sizes the
charge: the exception [SPEC.md](SPEC.md#allocation-budget)'s
error-precedence rule makes for an operand a charge is computed from. An
ungridded register or a row or column index outside its axis raises the
fault it raised before this metering existed, having charged only
`BASE_STEPS`; a scan that is going to happen pays for its full extent
up front, whether or not it short-circuits. `ROWFIND` and `COLFIND` are
charged for the whole row or column even though they stop at the first
match, for the same reason the equality expansions are charged their worst
case: what the scan will actually touch is not known until it has run.

The extent is program-controlled and bounded only by the register's declared
size, which `RESIZE` checks (`rows * cols <= size`). That is an allocation
bound, not a work-per-step bound: a register declared with the whole
allocation budget can be gridded as a single row, and at `BASE_STEPS` alone
one `ROWSUM` over it would buy a scan of the entire budget for one step.

`RESIZE` itself is not charged beyond the base cost. It stores `rows` and
`cols` after checking them and touches no cell; the work its dimensions
imply is charged to the scans that read them.

Every opcode not listed above -- including `BQMX`, `SQMX`, `XQMX`, and
`RANGE` whenever it actually opens a loop -- charges only `BASE_STEPS`. This
is stated explicitly rather than left to inference, because both cases look
at first glance like they should cost more:

- **`RANGE` is not charged when it opens a loop.** `RANGE` pops `start` and
  `count` and stores only the loop frame's `current`/`end` bounds; it
  materialises no values. The loop it opens is still metered -- every `NEXT`
  that advances the loop pays `BASE_STEPS` for its own dispatch -- so
  entering a loop is O(1) work and is priced accordingly.

  Skipping one is not. When `count <= 0` (and, for `ITER`, when the slice is
  empty) the body is not entered: the implementation instead scans forward
  through the instruction stream, tracking nesting depth, until it reaches
  the matching `NEXT`. That scan is O(body length), so each instruction it
  consumes -- including the terminating `NEXT` -- charges `BASE_STEPS`,
  exactly as a dispatched instruction does. Without this an empty-bodied
  loop in a hot path would rent an unmetered walk over the deployed
  bytecode for a handful of steps. The scanned instructions are metered but
  *not* dispatched, so they do not increment the instruction count; the step
  count is the observable quantity, and it includes them. A scan that runs
  off the end of the stream without finding its `NEXT` has still charged for
  every instruction it consumed before it faults.
- **`BQMX`, `SQMX`, and `XQMX` are not charged beyond the base cost.** These
  opcodes allocate an *empty* model: no coefficients are written, so there
  is nothing to charge `COEFF_WRITE_STEPS` for. This is unlike the sample
  allocators `BSMX`, `SSMX`, and `XSMX`, which fill a sample buffer with
  `size` values and are charged `size * SAMPLE_COPY_STEPS` for doing so. An
  implementer expecting the model and sample allocators to be priced
  symmetrically will guess wrong without this note.

## The Formulas

### `equality_expansion_steps`

```
equality_expansion_steps(n) = (n + pairs(n)) * COEFF_WRITE_STEPS
pairs(n) = (n * (n - 1)) / 2
```

One linear term per index and one quadratic term per unordered pair -- the
same shape as the byte-budget charge for the same expansion (the Rust VM's
`equality_expansion_bytes`, which the `XQMX size` row of `spec/xqvm/SPEC.md`'s
Runtime Limits table describes as an implementation-defined allocation
budget). All arithmetic is integer and saturating: `n * (n - 1)`,
`/ 2`, `n + pairs(n)`, and the final multiplication by `COEFF_WRITE_STEPS`
each saturate at `u64::MAX` rather than wrapping, so an `n` large enough to
overflow the pair count prices out to the maximum charge, which no step
limit admits (see [The Step Counter](#the-step-counter)), rather than
wrapping into an affordable number.

This is a worst-case bound, not a measurement of the work the expansion
actually does. Repeated indices in `indices` collide on the same sparse-map
key, so the expansion can write fewer entries than `equality_expansion_steps`
charges for. The charge must still be computed and paid before the
expansion runs, because the number of distinct entries the expansion will
produce is not known until after the collisions have been resolved, and a
program that could defer payment until then could make the host do
unbounded work for free.

### `model_eval_steps`

```
model_eval_steps(sample_len, linear, quadratic) = sample_len * SAMPLE_COPY_STEPS
                                                + linear * MODEL_TERM_STEPS
                                                + quadratic * MODEL_QUAD_TERM_STEPS
```

`linear` and `quadratic` are the model's linear-entry and quadratic-entry
counts: the number of its non-zero coefficients of each kind, since a write
that leaves a coefficient at `0` removes the entry ([SPEC.md](SPEC.md#xqmx)).
They are `linear_len` and `quadratic_len` below. A quadratic term reads the
sample at two variables, so it is priced at `MODEL_QUAD_TERM_STEPS`, which
was measured on the reference machine and comes to 1 step, the value of
`MODEL_TERM_STEPS`. The linear term was not re-measured there; it keeps its
`NOP`-ratio calibration of 1 step.
Every multiplication and addition saturates. The charge has two parts:
a step for each of the sample's `sample_len` elements, and a step for each
model term accumulated into the energy (`linear + quadratic` terms). Only
the second is work: `ENERGY` reads the sample at each term's variables (`i`,
and `j` for a quadratic term), not every element, so the per-element part
is a conservative overcharge. Both parts are computed and charged before the
accumulation begins.
The sample is read in place: `ENERGY` allocates nothing that scales with
the sample or the model, so it charges no memory.

### `value_copy_steps`

```
value_copy_steps(v) = match v:
    Unset | Int            -> 0
    VecInt(elements)        -> len(elements) * ELEMENT_COPY_STEPS
    Sample(s)                -> len(s.values) * SAMPLE_COPY_STEPS
    Model(m)                  -> (m.linear_len() + m.quadratic_len()) * COEFF_WRITE_STEPS
    VecXqmx(elements)         -> sum over elements of value_copy_steps(element)
```

Every intermediate sum and product saturates. Scalars (`Unset`, `Int`) are
free: copying one is a machine-word copy regardless of what value it holds.
Everything else is charged for what it actually holds -- copying a model
clones its coefficient maps, so the charge is proportional to how many
coefficients the model has, not to a fixed per-value cost. The `VecXqmx`
case recurses rather than inlining the `Model` formula, so an element is
charged for what it actually is: a vec of models costs the coefficient rate
per element, and a vec of samples the sample rate. `ITER` charges the same
elements one at a time through this same function, so the recursion is what
keeps a vec charged identically whether it is copied whole or iterated.
This function is the charge for `LVAL`, `INPUT`, and `OUTPUT` wherever the
value in question may be a model or a vector; the per-opcode table above
names it explicitly at each site.

## Known Slack: `EQUALITY` and the `ATLEAST` Family

`EQUALITY`, `ATLEAST`, and `ATLEASTW` each read the contents of their
`indices` register (and, for `EQUALITY` and `ATLEASTW`, the `coeffs`
register too) above the point where `equality_expansion_steps` is charged,
in order to validate vector lengths and compute the model growth the
expansion will require: `EQUALITY` scans `indices` for its largest element
and `ATLEASTW` sums `coeffs`. Each read is O(n) in the number of indices;
the charge that follows prices the O(n^2) expansion.

This means up to O(n) element reads happen before the step charge lands,
uncharged by `equality_expansion_steps` (which prices the expansion, not
the setup that determines its size). This is deliberate slack, not an
oversight: the charge cannot be sized before the vectors that size it have
been read, and the O(n) cost it hides is dominated by the O(n^2) charge
that follows for any `n` large enough to matter. `xqvm` reads the vectors
in place, so the setup is work and not memory: it makes no copy of either
register. A conforming implementation is not required to reproduce this
slack exactly -- the observable contract is the step *count*, defined by
the formulas above, not the sequence of internal reads that precedes it --
but an implementation that charges for the setup in addition to the
formula would overcharge relative to this specification and fail
conformance.

## Conformance

Step counts are observable: two implementations of this specification
executing the same program, against the same calldata, must report the
same total step count, and the same count at every point the count can be
observed (for example through a tracer). This is a stronger requirement
than agreeing on outputs, because two implementations can compute the same
result by different internal routes that would charge different amounts
under a less precisely specified metering scheme -- which is exactly why
the base cost, the per-opcode additional charges, the three formulas, and
the known slack above are all normative rather than left to
implementation discretion. The order in which an opcode validates its
register operands is observable in the same way, since it decides which
error a program with two ill-typed registers sees: `ENERGY` validates its
model register completely -- that it holds an XQMX, and that the XQMX is in
model mode -- before it looks at its sample register at all, and charges
only after both operands have passed, as
[SPEC.md](SPEC.md#allocation-budget)'s error-precedence rule places a
charge computed from its operands. Checking one property across both
operands before checking the other is not conforming: for `ENERGY r0 r1`
with a sample-mode XQMX in `r0` and an int in `r1`, the fault belongs to
`r0`.

The *identity* of that fault is `TypeMismatch`, which
[SPEC.md](SPEC.md#faults) fixes for every model-only opcode handed a sample,
whether an implementation tells the two apart by type or by a mode flag.
Normative here in addition are the operand order and the placement of the
charge after validation.

Step counts bound the work a *conforming* execution does, not the work an
instrumented one does. An implementation that snapshots register values
around each dispatch in order to drive a tracer copies O(register) data per
instruction that this specification does not charge for, because the
observable step count must not depend on whether a tracer is attached. An
embedder that meters untrusted programs must therefore run them untraced, or
account for the tracing overhead outside the step budget.

`xqvm/tests/integration.rs` and the `metering/` vectors under
`xqvm/tests/vectors/` carry step-count assertions written against this
specification; `xqvm/tests/metering_spec.rs` checks the constants table
above against `xqvm/src/metering.rs`.
