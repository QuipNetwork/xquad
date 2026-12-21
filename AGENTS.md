# AGENTS.md

This file is the authoritative, tool-neutral source of truth for AI coding assistants
and human contributors working in this repository. It holds repo-wide conventions for
any collaborator.

Tool-specific agent config files (`CLAUDE.md`, etc.) are not checked into git -- each
developer manages their own locally. Claude Code does not read `AGENTS.md` natively, so
Claude Code users should add a gitignored `CLAUDE.md` (or `CLAUDE.local.md`) whose first
line is `@AGENTS.md` to auto-load this file. Personal, repository-specific overrides go
in `AGENTS.local.md` (gitignored), imported at the end of this file and silently skipped
for anyone who does not have one.

The **XQuad Toolchain** is a hardware-agnostic quantum VM and SDK: a problem is
expressed once in XQVM bytecode and executed on any supported quantum backend
(annealers, gate-based chips, etc.). Think LLVM for quantum computing. The codebase
is dual-language: a Rust core (VM, assembler, bytecode) with Python interfaces
(constraint programming DSL, solver adapters, FFI bindings, the `xquad` CLI).

You are a senior engineer with deep expertise in Rust 2024 edition and Python 3.13+,
specializing in compiler engineering, systems programming, and high-performance
quantum computing SDKs. You emphasize memory safety, zero-cost abstractions, and
cross-language correctness.

## Quick-Reference Commands

```sh
# Full suite (what CI runs)
make all              # fmt + lint + test (Rust + Python)
make xquad            # bootstrap local dev: Python venv, including the xquad CLI
make install-hooks    # point git at .githooks/ pre-commit hook

# Preflight (run locally exactly what CI enforces; N/A a language you didn't touch)
make preflight         # preflight-rs + preflight-py + preflight-docs + preflight-policy
make preflight-rs      # fmt, clippy, rustdoc, deny (root + pallet fixture), unit/integration/doc tests + vectors, coverage report, wasm, pallet fixture
make preflight-py      # taplo, uv.lock freshness, pip-audit + licenses, ruff format + lint, pytest, example smoke, xqffi stubs, cache-keys
make preflight-docs    # generated-doc freshness + docs drift + README length + prose (fetches the pinned vale)
make preflight-release # crate packaging dry-run + the xquad Python dist (needs maturin/twine/uv/zig; not in `preflight`)

# Rust
make fmt              # cargo fmt + taplo fmt + ruff format
make lint             # lint-clippy + lint-doc + lint-deny-rs + lint-py + lint-deny-py + fmt-check
make lint-clippy      # cargo clippy --workspace --all-targets --all-features -- -D warnings
make lint-doc         # RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
make lint-deny-rs     # cargo deny check
make lint-deny-fixture # cargo deny over fixtures/pallet-xqvm, with its own deny.toml
make test             # test-unit-rs + test-integ-rs + test-doc + test-py
make test-unit-rs     # cargo nextest run --workspace --all-features --lib
make test-integ-rs    # cargo nextest run --workspace --all-features --test '*' (includes the vectors)
make test-doc         # cargo test --doc --workspace --all-features
make test-miri        # cargo +nightly miri test --workspace --all-features
make deps             # install rustup components + pinned cargo tools
make deps-miri        # install nightly + miri

# Single Rust test by name
cargo nextest run --workspace -E 'test(my_test_name)'
cargo test --workspace my_test_name

# Python
make deps-py          # uv sync: the root xquad project editable, xqffi's .so built from current Rust
make fmt-py           # ruff format across all Python packages
make fmt-check-py     # ruff format --check
make lint-py          # ruff check across all Python packages
make test-py          # pytest xqcp/tests xqsa/tests xquad/tests scripts/tests
make check-uv-lock     # uv lock --check -- fails if uv.lock is stale against pyproject.toml
make regen-uv-lock     # uv lock with the pinned UV_VERSION; never a plain `uv lock`
make lint-deny-py      # pip-audit + license check over every uv.lock package, against python-deny.toml
make check-xqffi-fresh # uv sync --extra dwave + import xquad -- asserts the xqffi cdylib is
                       # fresh; mutates .venv/, re-run `make deps-py` afterwards
make check-stubs      # mypy stubtest + fault docstrings -- the xqffi .pyi stubs match the built module
make check-cache-keys # every workspace file the xqffi build reads matches a uv cache-keys entry
make repl             # Python REPL with xqffi, xqcp, xqsa and xquad importable

# Windows has no make: test-py and test-quip-sign in one PowerShell script (CI test:windows)
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\run-windows-tests.ps1

# Conformance and examples
make test-rust        # test-unit-rs + test-integ-rs + test-doc + conformance-coverage (CI test:rust)
make test-python      # test-py + example-smoke (CI test:python)
make conformance      # the specification vectors: cargo test -p xqvm --test vectors
make conformance-coverage # report which opcodes the vectors reach
make example-smoke    # run every example on the XQVM, check valid == 1

# Documentation
make build-docs            # mdbook build
make regen-docs            # regenerate generated opcode and example book pages
make check-docs-generated  # assert generated docs match regenerated output
make check-docs-drift      # guard book prose, SUMMARY.md coverage, and page links
make check-docs-mermaid    # assert book diagrams rendered (needs make build-docs first)
make check-docs-readme     # guard published package READMEs against the 100-line limit
make check-docs-prose      # Vale over the handwritten book pages, at VALE_VERSION in the
                           # Makefile: a vale on PATH at that version, else the release
                           # fetched once into ~/.cache/xquad/vale/<version>/
make serve-docs            # mdbook serve --open
make preview-docs          # serve the book as the developer portal renders it, re-synced on save
make check-docs-portal     # build the book with the pinned portal and run its checks (CI docs:build);
                           # both need Node 22.18+ and the network; PORTAL_DIR=<path> uses another checkout

# Changelog (CHANGELOG.md is gitignored; cliff.toml + git history is source of truth)
make changelog                              # generate CHANGELOG.md (preview unreleased)
make changelog-release VERSION=v0.2.0       # preview a tag's release notes (renders exactly one section)
make render-changelog                       # render-only validation (lint smoke)
make check-release-notes                    # regression guard: every release renders exactly one section
make check-changelog-filters                # what the release notes list: no ticket ids, internal entries or skipped commits
make release-page VERSION=v0.7.0            # the whole release page release:notes publishes (SUMMARY=<file> before the tag)

# Versions and branches (docs/guide/gitflow-protocol.md is normative)
make list-version-sites                     # every place a release version is written
make set-version VERSION=0.4.1-dev          # write them all; then cargo check && make regen-uv-lock
make check-branch-containment               # last release tag in dev, origin/main in release/* (no-op elsewhere)
```

## Shared Conventions

### License Header

Every new source file must begin with the AGPL license header. Use `//` comments for Rust, `#` comments for Python. In Zed, the `agpl` snippet (`.zed/snippets.json`) inserts the Rust header automatically.

```
Copyright (C) 2026 Postquant Labs Incorporated

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program.  If not, see <https://www.gnu.org/licenses/>.

SPDX-License-Identifier: AGPL-3.0-or-later
```

### DCO Sign-Off

Commits must be signed off: `git commit -s` (DCO requirement from `CONTRIBUTING.md`).

### Branching

Two long-lived branches. [`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md) is normative for routing, releases, betas and the back-merge; do not restate it. Before 1.0:

- **`main`** is the non-breaking line, at the next patch's `-dev` version. Everything lands by merge request, except the version bump that reopens it after a release: the code owners push that directly, and `verify:policy` (`scripts/check-main-direct-push.sh`) fails any other direct push.
- **`dev`** is the breaking line, at the next minor's `-dev` version. Maintainers push to it for back-merges and version bumps only. Anything authored goes through a merge request, because a direct push skips the title check and the atomic spec-MR rule.

Route every change by one question: **does it break?** Before 1.0 the minor is the breaking bump, so "is this a fix?" is the wrong question -- a non-breaking feature goes to `main` and a breaking fix goes to `dev`. A breaking change branches from `dev`, targets `dev`, and carries `!` in its merge request title and commit subjects. Everything else branches from and targets `main`. There is no `hotfix/` branch before 1.0. Branch names stay `feature/qui-<id>` on either line; the target is set on the merge request, not in the name.

When opening a merge request, answer the **Compatibility** block in `.gitlab/merge_request_templates/default.md` -- GitLab auto-populates that template, and its answer decides the target branch, so it has to match the branch chosen on the form. Leaving it blank means an unrouted change. A non-breaking claim needs two or three lines naming what the change touched and why a consumer pinned to the current minor can take it without editing their code. Releases use `release.md` instead, and `release:prepare` opens that merge request from CI when a `release/vX.Y.Z` branch is pushed. An agent may fill its "Checked by CI" boxes from the jobs they name, and never ticks a box under "Checked by a person".

Nothing is squashed on merge. The one exception is post-1.0 `hotfix/*` into `main`.

Feature branches stay linear: update one by rebasing onto its target, never by merging the target in, and merge stacked merge requests bottom-up rather than into each other. A merge commit inside a branch reaches the line with it; `verify:policy` fails the merge request. See "Merge commits" in the git protocol.

### Conventional Commits

All commit messages must follow the [Conventional Commits](https://www.conventionalcommits.org/) format:

```
<type>(<scope>): <subject>

[optional body]

[optional footer(s)]
```

**Types:** `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`, `security`, `deprecate`, `release`

**Scope** is optional. When used, it should be the crate or package name (e.g. `xqvm`, `xqcp`, `xqasm`).

**Rules:**
- Subject line: imperative mood, lowercase start, no trailing period, max 72 characters
- Body: wrap at 72 characters, explain what and why
- Footer: reference the tracking issue (e.g. `Fixes #123`) to auto-link and close it on merge
- Breaking changes: append `!` after type/scope (e.g. `feat(xqvm)!: remove deprecated API`) or add a `BREAKING CHANGE:` footer
- NEVER add `Co-Authored-By` trailers for AI assistants

**Example:**

```
fix(xqasm): handle forward label references in nested loops

The two-pass label resolver was not accounting for label offsets
inside nested RANGE blocks, causing incorrect jump targets when
a forward reference crossed a loop boundary.

Fixes #456
```

### Post-Edit Linting

After modifying files, run `make fmt` to format everything, or the per-file equivalents from the commands section: `cargo fmt` for Rust, `uvx ruff@<pinned version> check --fix <file>` + `uvx ruff@<pinned version> format <file>` for Python (pin lives in the Makefile's `RUFF_VERSION`), `taplo fmt` for TOML.

### Constraints

- NEVER use emojis in code, documentation, or commit messages.
- NEVER use em-dash in documentation -- prefer using `--`.
- Use 4 spaces for indentation (no tabs).
- Aggregate edits to a single file into one pass. Do not thrash multiple small edits to the same file in sequence.

### Naming

- `snake_case` for functions, modules, and variables.
- `PascalCase` for types, traits, and classes.
- Follow `CONTRIBUTING.md` for additional Rust conventions and ruff/pycodestyle for Python.

## Rust

### Principles

- **Safety First:** zero `unsafe` code unless absolutely necessary. All `unsafe` usage must be documented with `// SAFETY: invariants` and tested with `cargo +nightly miri test`.
- **Idiomatic Rust:** follow `CONTRIBUTING.md` for contribution standards and idiomatic code.
- **Functional-style code:** prefer functional interfaces over imperative code. Use imperative code if functional-style code is less clear.
- **Performance:** zero-cost abstractions. Be efficient in terms of memory use and performance. Prefer stack allocation over heap.
- **Ownership:** design ownership/borrowing structures *before* writing logic.
- **DRY:** extract repeated error construction, span computation, and validation logic into private helper functions. Duplicated patterns are a signal to introduce a named abstraction -- even for internal, non-public code.

### Development Workflow

- **Architecture:** analyze crates, lifetimes, and public APIs first (methods, traits, etc.). Identify possible code repetition and eliminate it as early as possible.
- **Implementation:**
  - Prefer to use already existent libraries instead of reinventing the wheel.
  - Do not use `unwrap()`. Use safer alternatives.
  - Avoid subscripting or explicit slicing (e.g. `foo[3]`, `bar[0..2]`) and use `get`, `get_mut` instead.
  - Use `panic`s and `assert`s only for testing and invariant violations.
  - Avoid vague error messages, attach wider context to error messages to improve debugging availability.
  - Use `miette` (`eyreish` sub-module) for application errors.
  - Use `clap` for CLIs.
  - Use `rayon` for CPU-bound tasks that may benefit from parallelism.
  - The workspace enforces `unsafe-code = "deny"` and `rust-2018-idioms = "deny"` as hard errors. Key warnings that become blocking on CI: `indexing-slicing` (use `.get()`/`.get_mut()` with proper error handling instead of `[]`), `unused-results` (must handle or discard with `let _ =`).
- **Code organisation:**
  - Organise code in crates that takes up to one responsibility.
  - Every crate should consist of `lib.rs` -- facade module that exposes public API by re-exporting other module items. Keep inner modules as private as possible.
  - Design code using `newtype`s rather than type aliases.
- **Writing tests:**
  - Write unit tests for every change, take care of edge cases, use fuzzy testing if possible.
  - Write integration tests in `tests/` directory.
  - Write micro-benchmarks in `benches/` directory.
- **Documentation:** document every publicly exposed element of API with this format:

  ```rust
  /// Short description, up to two sentences: Does this and that.
  ///
  /// Paragraph with a longer description of the code logic and behavior on certain inputs.
  ///
  /// # Examples
  ///
  /// ```rust
  /// let foo: Foo = Foo::foo();
  /// assert!(foo.works_ok());
  /// ```
  ///
  /// # Panics
  /// Description when function panics for unexpected reason.
  ///
  /// # Errors
  /// Description when the function returns a business logic error.
  ///
  /// # Safety
  /// Safety invariants and how the function is safe to use, if marked `unsafe`.
  ```

  When documenting a publicly exposed module, write a simple description of what the module is doing and how to use code written there. Add examples of how to use the API inside the module.
- **Review:** perform a self-review of API surface area for ergonomics, safety, and code repetitions.
- **Validation:** run `make lint` for checking lints. Then run `make test` to test the code.
- **License compliance:** check compliancy of libraries added to the project.
  - Check whether `cargo deny` passes.
  - If not, check if the license of the library is compatible with `AGPL-3.0-or-later`.
  - If compatible, add the license to `deny.toml`.
  - If not compatible, look for compatible alternatives in `crates.io`.
  - If there are no alternatives, write yourself a code that will fulfill the same needs.
  - Update `NOTICE` file accordingly as the library added to the project.
  - Python dependencies follow the same rule through `make lint-deny-py` and `python-deny.toml`: a compatible license goes in its `allow` list, a package whose metadata states no SPDX license, or leaves out components its wheel bundles, gets a `clarify` entry, for the locked version, read from its LICENSE files.

### Staff-Level Responsibilities

- Focus on reducing complexity in `Cargo.toml`.
- Optimize for build times (parallel processing, reducing dependencies).
- Ensure high test coverage for edge cases (fuzz testing if necessary).
- If the dependency is used widely enough, add it to the Cargo workspace (like `thiserror`, `rayon` or `itertools`).

### Architecture

#### Crate Map

| Crate | Path | Role |
| --- | --- | --- |
| `xqvm` | `xqvm/` | Bytecode definitions, opcode table, instruction types, builder, codec, stream reader, VM interpreter, disassembler |
| `xqasm` | `xqasm/` | Text assembler: pest parser -> AST -> bytecode |
| `xqffi` | `xqffi/` | PyO3 bindings exposing xqasm + xqvm to Python |

#### Key Patterns

**X-Macro opcode table** (`xqvm/src/bytecode/types/table.rs`) -- The `opcodes!` macro is the single source of truth for all 93 instructions. The `Opcode` enum, `Instruction` enum, mnemonic strings, and operand arity are all derived from it. When adding or changing an opcode, edit only this table.

**Two-pass label resolution** (`xqvm/src/bytecode/builder.rs`) -- `InstructionBuilder` records unresolved jump fixups on the first pass and patches offsets at `build()` time, supporting both forward and backward label references.

**Binary codec** (`xqvm/src/bytecode/codec.rs`) -- Uses `oxicode` with BE fixint encoding: opcode byte followed by operand fields at their natural width in big-endian byte order (`i16` = 2 bytes, `[u8; N]` = N bytes, `u8`/`Register` = 1 byte). No varints, no length prefixes. `InstructionStream` (`stream.rs`) is an incremental seekable reader over encoded bytes. Mnemonic strings inside the bytecode crate use `pastey` for no-std compact string storage (avoids heap allocation for fixed-length identifiers).

**Assembly pipeline** (`xqasm/`) -- `pest` grammar -> `ast::Program` -> `assembler::assemble()` -> `InstructionBuilder` -> `codec::encode`. Rich `miette` diagnostics with source spans are emitted at the assembler stage.

**VM interpreter** (`xqvm/`) -- `Vm` executes a `Program` (raw instruction bytes) through `bytecode::Cursor`, a crate-internal, label-free reader that decodes exactly as `InstructionStream` does. State: 256-slot register file (`RegVal` enum: `Int(i64)`, `VecInt(Vec<i64>)`, `VecXqmx(Vec<XqmxModel>)`, `Model(XqmxModel)`, `Sample(XqmxSample)`), an unbounded integer stack, and a loop stack of `LoopFrame` records (one per `RANGE`/`ITER`). `StepResult` drives control flow: `Continue`, `Jump(offset)`, `Halt`, `StartLoop`. Default step limit is 10,000,000 (configurable via `set_step_limit()`). A second budget bounds memory: every allocating opcode is charged bytes before it allocates, against a 1 GiB default (configurable via `set_memory_limit()`), and raises `MemoryLimitExceeded` when it cannot pay. Calldata and output slots are injected before `run()` via `set_calldata()` / `set_output_slots()`. VM errors carry `into_diagnostic(&program, source_name)` which disassembles the failing offset for miette source annotation. `clippy::result_large_err` is explicitly allowed in the asm crate because `NamedSource<Arc<str>>` on the error path is intentional.

#### Instruction Set Categories (93 total)

Control flow, stack/register I/O, arithmetic (including `SQR`, `ABS`, `INC`, `DEC`, `MIN`, `MAX`), comparison, logical/bitwise, QUBO/Ising/integer matrix allocators (`BQMX`, `SQMX`, `XQMX`), sample allocators, vector ops, index math, matrix coefficient access, grid ops, high-level constraints (`ONEHOTR`, `ONEHOTC`, `EXCLUDE`, `IMPLIES`, `EQUALITY`, `ATLEAST`, `ATLEASTW`, `REDUCE`), and `ENERGY`.

## Python

### Dependencies & Environment

- **Dependencies:** manage via the repo-root `pyproject.toml`, the one Python project. It is the `xquad` distribution, built by maturin: `[project]` carries the dependencies and extras of all four packages, `[tool.maturin]` what goes into the wheel, and `[dependency-groups]` the dev-tool pins (maturin, pytest, pyyaml, ruff). There is no per-package `pyproject.toml`. Never modify the dev-dep pins without explicit user approval.
- **Dependency policy:** `make lint-deny-py` holds every package in `uv.lock` (all extras and groups) to `python-deny.toml`, the Python counterpart of `deny.toml`: it fails on any pip-audit advisory and on any license outside the allow list. Fix an advisory by bumping the package with `uvx uv@<UV_VERSION> lock --upgrade-package <name>`; add an `ignore` entry only when no fixed release resolves, with the reason. Entries that match nothing in the lock fail the check, so remove a waiver together with the package it waived.
- **Virtual environment:** always use the repo's `.venv/` managed by `uv sync`. Never install packages globally or create ad-hoc venvs. Invoke scripts and tests through the `make` targets or `uv run`, which picks up the packages without a manual activation step. The project installs editable, so a Python edit anywhere (including the `xqffi` shim and `.pyi` stubs in `xqffi/`) is live with no reinstall. The root `pyproject.toml` lists the cdylib's Rust inputs as uv `cache-keys`, so any `uv sync` or `uv run` rebuilds `xqffi` after a Rust edit in `xqffi`, `xqvm` or `xqasm`; uv compares modification times, so a copy that keeps an old mtime over new content is not seen. `make check-cache-keys` fails when the build reads a workspace file that list does not match, so a new build script, path crate or `include_str!` target gets a key in the same change. maturin writes the compiled extension to `xqffi/xqffi.*.so` in the tree (gitignored); if it is deleted while `.venv/` stays, `uv sync` sees nothing to do and `import xqffi` fails, so `scripts/ensure-xqffi.sh` reinstalls the project when the file is missing; `make deps-py` and every target that runs its own `uv sync` call it (`uv sync --reinstall-package xquad` by hand). It cannot be a non-editable install: with `xqffi/__init__.py` at the repo root, Python run from the root imports the source tree ahead of site-packages. The make targets pass `--no-sync` to skip a second resolve after their own sync. For an extra, `uv sync --extra <name>`, then `uv run ...`; `uv run` keeps an installed extra, but a plain `uv sync`, including the one in `make deps-py` and `make test-py`, removes it again.
- **Setup:** `make deps-py` runs `uv sync`, which builds `xqffi` through maturin with `cargo --locked` (the root `pyproject.toml`'s `config-settings-package`, keyed on `xquad`). The editable install's `.pth` puts the repo root on `sys.path`. Re-run after pulls that touch Rust sources or Python deps.

### Package Map

All four ship in the one `xquad` PyPI distribution (`pip install xquad`); none is published on its own.

| Package | Path | Role |
| --- | --- | --- |
| `xqcp` | `xqcp/` | High-level constraint programming DSL compiling to XQVM assembly |
| `xqsa` | `xqsa/` | Solver adapters for XQMX models (dwave-samplers; pluggable solver interface) |
| `xqffi` | `xqffi/` | PyO3 FFI bindings (maturin-built); the directory is both the Rust crate and the Python package (shim, `.pyi` stubs, built `.so`) |
| `xquad` | `xquad/` | Umbrella package aliasing xqffi, xqcp, xqsa under one namespace; the `xquad` CLI (`xquad vm` asm, dis, run, check) |

### Testing

`make test-py` runs pytest across `xqcp/tests`, `xqsa/tests`, `xquad/tests`, `scripts/tests`. Test paths are configured in the root `pyproject.toml` under `[tool.pytest.ini_options]`.

## Cross-Language

### Specifications

The `spec/` directory contains authoritative specifications for each toolchain component. Read the relevant spec before modifying that component:

- `spec/xqvm/` -- XQVM architecture (opcodes, control flow, type system, encoding)
- `spec/xqcp/README.md` -- XQCP constraint programming DSL
- `spec/xqsa/README.md` -- XQSA solver adapter interface

Spec changes are governed by the conformance harness: any modification affecting the opcode table, control-flow rules, stack depth, type system, or HLF expansions must be mirrored in `xqvm/opcodes.yaml`. The `xqvm` build compares that file with the `opcodes!` table at compile time (`xqvm/src/bytecode/types/parity.rs`), so a mismatch fails the build.

### Conformance Vectors

The specification vectors live in `xqvm/tests/vectors/` and run as the `xqvm` crate's `vectors` test target (`cargo test -p xqvm --test vectors`); `xqvm/tests/vectors/README.md` documents the format. New semantics require a new vector, written from the spec rather than from the VM's output; a mismatch fails CI with no drift-tracking middle ground.

### Atomic Spec-MR Rule

Any MR that changes VM semantics must touch **all three** layers in the same MR: (1) `spec/xqvm/*.md`, (2) `xqvm/src/**/*.rs`, (3) `xqvm/tests/vectors/**` or `xqvm/opcodes.yaml`. CI enforces this via `verify:policy` (`scripts/check-atomic-spec-mr.sh`). MRs touching 0 or all 3 layers pass; partial changes (1-2 layers) fail.

For deliberately one-sided changes (e.g. a spec clarification of behaviour the VM already has), add an `Atomic-Spec-Exempt: QUI-<id> <reason>` trailer to a commit message. It goes in the message's last paragraph at column 0, beside the sign-off, with the whole reason and the ticket on that one line; git reads trailers from the last paragraph only and truncates a wrapped reason, so the guard fails on either instead of bypassing. A `Fixes QUI-NNN` footer may share the paragraph but not the line directly below the trailer. The guard scans every commit in the MR range and bypasses when it finds at least one well-formed trailer. See `docs/guide/development-workflow.md` for the full rationale and exempt cases.

### Opcode Addition Gate

Adding a row to the `opcodes!` table in `xqvm/src/bytecode/types/table.rs` is a change to VM semantics. The MR that adds it argues in its description that the new opcode clears all six clauses of the on-chain admissibility bar: no floating point, no host I/O or ambient state, no nondeterministic iteration order, bounded allocation, bounded per-instruction work, and behaviour specified in `spec/xqvm/` with a conformance vector covering it. An opcode that cannot clear all six does not ship; the operation belongs in `xqcp`, `xqsa`, the `xquad` API or a helper library instead.

There is deliberately no CI guard for this one -- it is a correctness argument a reviewer weighs, not a string a script can find. `docs/guide/development-workflow.md` is required reading before changing VM semantics and carries the six clauses in full.

### Rust-Python Bindings (xqffi)

`uv sync` builds it through maturin (handled by `make deps-py`).

### Examples & Smoke Tests

`examples/tsp/` (Travelling Salesman) and `examples/maxcut/` (Max-Cut) each consist of `.xqasm` programs driven by a Python runner (`runner.py`) that runs them on the Rust VM through `xquad.vm.VM`. These are the canonical references for how host code loads and runs `.xqasm` programs via the toolchain. `make example-smoke` runs every example once and checks it produces a valid solution (`valid == 1`); the check is invariant-based, not golden-file diffing.

### CI Pipeline

Five phases, each answering one question about the change. `verify` and
`test` read as synonyms, so the boundary is stated explicitly rather than
left to be inferred per job -- an unwritten boundary is exactly how the
old `lint` stage decayed into four unrelated concerns (source formatting,
Rust compilation, cross-language checks, release packaging) that
happened to share a stage barrier and nothing else:

- **`verify`** asks whether something matches what it is required to
  match -- a licence against policy, a lockfile against its manifests.
- **`test`** asks whether something does what it should when actually
  executed. Not a static-vs-dynamic split (`verify:xqffi` imports the
  built extension); it is consistency between artefacts versus
  correctness of one artefact.

| Phase | Question it answers | What it covers |
| --- | --- | --- |
| `verify` | Does the workspace match what it's required to match? | clippy, rustdoc, cargo-deny (root workspace and pallet fixture), ruff, `uv.lock` freshness, Python advisories and licenses (pip-audit, `python-deny.toml`), the fresh-xqffi-cdylib check, the xqffi type-stub check, the uv cache-keys completeness check, atomic spec-MR guard, commit-message guard, merge-request-title guard, branch containment guard, changelog render and filter check |
| `test` | Does the workspace do what it should when executed? | unit, integration, doc tests, the specification vectors and their coverage report (Rust); pytest and example smoke tests (Python); Quip signing-layer tests; WASM no_std tests; Substrate pallet fixture; the Python suite and the signing-layer tests on native Windows |
| `hardware` | Does it work on real hardware? | CUDA, D-Wave QPU, and Metal solver tests on real hardware (protected refs only) |
| `docs` | Is the documentation correct and buildable? | generated-docs freshness, docs drift guard, package README length guard, book build and checks on the developer portal's own code, GitLab Pages publish (release tags only) |
| `release` | Is the artefact publishable, and (on a tag) published? | `release:validate` packaging checks on every pipeline including tags; crates.io + PyPI publishing and GitLab Release notes via git-cliff on a pushed tag |

**Gating topology.** `verify:*` and `test:*` jobs all carry `needs: []`
and start together at t=0 -- peers, not a chain; a `verify` failure does
not hold `test` back. Every `hardware:*` job then `needs:` the full
verify+test set but `test:windows` (see "Windows" below), so nothing
touches real hardware before the code is known to compile and pass its
own test suite -- a GPU, a metered D-Wave QPU token, and a macOS runner
are all scarce and/or billed, and none of them should be spent on code
that does not even build. `docs:*` and `release:validate` jobs in turn
`needs:` verify+test+hardware, and the tag-only publish chain
(`release:crates` -> `release:pypi` -> `release:notes`) is gated
transitively through `release:validate`'s `needs:` edge rather than
through the stage barrier -- so the documentation site and the release
path both wait on hardware being proven, not just on the workspace
compiling. The accepted tradeoff: an offline GPU runner or an expired
D-Wave token stalls the documentation site, even though nothing in the
docs content depends on hardware passing -- we would rather stall the
docs than publish a book describing an opcode or solver behaviour the
hardware suite just proved broken. On a tag the same gate now sits ahead
of the publish chain too, so the same expired token stalls a release and
not just the docs -- `test:substrate`'s cold-cache build is the largest
single wait on that path. The exact graph and per-edge reasoning
(including why `hardware:*` needs are marked `optional: true`) live in
`.gitlab/ci/setup.yml`'s "Dependency gating" section.

**Path gating.** Five jobs do not run on every pipeline. `test:wasm` and
`test:substrate` are gated on `rules: changes:`, because each builds one
crate (`xqvm`) into one fixture and so has a narrow, writable input
footprint, while every other job in the pipeline is a whole-workspace
check whose verdict a change anywhere can flip. They are the two most
expensive jobs in the pipeline and the least often relevant, so gating
them is most of the merge-request latency available to save.
`verify:substrate-deny` runs cargo-deny over the pallet fixture's graph,
which needs the same polkadot-sdk download, and is gated the same way.
`release:macos-wheels` builds the macOS wheels on the small, shared Mac
runner pool, and runs only when the wheel build's inputs change.
`test:windows` runs the Python suite on `hopper`, the group's one Windows
machine. Its path list is most of the tree, since the suite is a
whole-workspace check; the gate is there so that a merge request touching
only docs, the spec or the other CI files does not depend on that one
machine being up, because the project merges only on a green pipeline.
All five stay unconditional on protected refs and on tags: the gate
buys latency, not coverage, and a path list is a claim about a build
graph that can be wrong -- keeping the protected refs unconditional
means a wrong list costs a late signal on `main` rather than a shipped
regression. Because any of them can be absent, every `needs:` edge into
them is `optional: true`; GitLab refuses to create a pipeline whose job
needs an absent job. The two edges into `release:macos-wheels`, from
`release:crates` and `release:pypi`, are the exception: all three run on
every release tag, so that job is never absent where they are present.
`test:windows` has no edge into it at all. The path lists, the
per-clause reasoning, and the per-entry justification live in
`.gitlab/ci/test.yml`'s "Path gating" section and beside `test:windows`
at the bottom of that file, beside `verify:substrate-deny` in
`.gitlab/ci/verify.yml`, and beside `release:macos-wheels` in
`.gitlab/ci/release.yml`. Local `make preflight-rs` runs the first three
targets unconditionally; `make check-macos-wheels` runs the fourth on an
Apple Silicon Mac, and `scripts/run-windows-tests.ps1` runs the fifth on
a Windows machine.

**Windows.** `test:windows` fails hard, so a Windows regression turns the
pipeline red and blocks the merge request it ran on, but it is in
neither `.needs-gates` list: no `hardware:*`, `docs:*` or release job
waits on it, and a tag publishes whether or not `hopper` is up. Windows
installs from the sdist, so nothing a tag uploads depends on that job;
the release merge request's checklist asks for it green instead. When
`hopper` is down for longer than a retry, set the project CI/CD variable
`XQUAD_WINDOWS_SUITE` to `off`: the job is then created nowhere, and
nothing tests Windows until the variable is removed. The script reads its
uv pin from the Makefile and repeats the `test-py` and `test-quip-sign`
selections, which `scripts/tests/test_run_windows_tests.py` holds to the
Makefile's.

`hopper` is one persistent machine, and the same runner account runs
merge request code and protected-ref and tag jobs on it, so a merge
request could leave something behind for a later protected run. The job
sets `XQUAD_WINDOWS_BUILD_DIR_TOOLS=1`, which makes the script fetch uv,
rustup and the toolchain into the build directory on every run, the first
two against pinned checksums, keep `CARGO_HOME`, `RUSTUP_HOME` and `TEMP`
there, drop the runner account's profile from `PATH`, clear the
environment variables that steer those tools, read no user-level uv
config, and fail if a tool resolves anywhere else, if uv has a system
config, or if a cargo config or a `pyproject.toml` sits above the
checkout; run by hand without it, the script uses the host's rustup. A
`UV_VERSION` bump in the Makefile needs the new checksum in
`scripts/run-windows-tests.ps1`. The cache holds no rustup proxies, and
protected refs and tags push it without restoring it: with no cache
server the runner keeps the archives as plain files on `hopper`, which
merge request code can overwrite whatever key its YAML names, and
`target/` holds build-script executables. Those runs therefore build
cold, and merge requests queue behind them for `hopper`. What a protected
run still takes from the host -- the system tools, the runner's own `PATH`
directory, and files the runner account can write outside the build
directory that a tool finds on its own -- only a runner that keeps merge
request jobs off that account removes; `test:windows`' comment in
`.gitlab/ci/test.yml` and QUI-2713 carry the detail.

**CI signals.** Three reds are expected, and each means a step of the release protocol is outstanding rather than that something is broken. Do not "fix" any of them by anything but the step it names:

- **`dev` red from `check-branch-containment`** (in `verify:policy`): a release tag on `main` is not yet in `dev`. Every push pipeline on `dev` stays red until someone back-merges `main` into `dev`. Ordinary merges into `main` between releases do not trigger it. Merge requests into `dev` are not judged by it, so work continues in parallel, except in the next case.
- **`docs:build` red on merge requests into `dev`, naming a page last published in a patch release**: that release added a book page and `dev` does not have it yet. Back-merge `main` into `dev`, then run a new pipeline on each merge request: it builds the merged result, so it has the page. Retrying the old job does not help. A rebase is needed only for a branch that conflicts, or to pass the check locally. On `dev` itself the job is skipped until then, behind the red `verify:policy` above. Never list the page in `docs/book/moved.json`, whatever the message suggests: that would redirect a page the back-merge is about to bring back.
- **`main` red from `check-version-sites`** (in `release:validate`): `main` carries a release version. This follows every release merge until the direct push reopening `main` at the next patch's `-dev` version lands.

One more is a gate, not a signal: a merge request from `release/*` fails `verify:policy` when the release branch does not contain `origin/main`. The fix is a back-merge of `main` into the release branch.

**Naming.** A job's name prefix is its phase (`verify:rust` runs in the
`verify` stage, `docs:build` in `docs`) -- that is the CI-side taxonomy.
The Makefile stays action-first (`<action>-<subject>`, e.g. `lint-rust`,
`check-docs-portal`) -- that is the local-workflow taxonomy -- so most job
names do not map onto their target mechanically: `verify:rust` runs `make -k
lint-rust`, `docs:build` runs `make -k check-docs-portal`. CI always invokes
these with `-k` so every prerequisite in a merged job is attempted even
after one fails; a plain local `make lint-rust` fails fast on the first,
like any other non-`-k` target.

Jobs are authored in per-stage files under `.gitlab/ci/` and composed via `include:` in the root `.gitlab-ci.yml`.

### Changelog

`CHANGELOG.md` is **not** committed to the source tree. The source of truth is `cliff.toml` plus the conventional-commit log; the file is regenerated on demand via `make changelog` and published as the GitLab Release description on tag (`release:notes` in `.gitlab/ci/release.yml`).

Caveats:

- Pre-conventional-commits history (everything before QUI-480) is filtered out by `filter_unconventional = true`; only commits on or after the QUI-480 enforcement appear in the rendered output. `make changelog` renders the whole unreleased history with no other scoping, so an empty render is the expected state until the first user-visible `feat`/`fix` lands.
- `chore`, `style`, `test`, `ci`, `build`, `release` are **dropped silently** -- if a commit under one of those types ships a user-visible change (e.g. a security-relevant dep bump under `chore`), promote it to `feat`/`fix`/`security` before merging or it will be invisible in release notes. So are the scopes `ci`, `scripts`, `plan`, `agents` and `conformance` under any type, and any commit with a `Changelog: skip` trailer. A breaking change is the exception to all of these: it is always listed, in its type's group or under Changed for a dropped type. `make check-changelog-filters` (in `lint-policy`) holds `cliff.toml` to these rules. Ticket ids are stripped from subjects, in any case: the release page is public. A release summary that names one is tagged with the "summary missing" placeholder instead, and `release:notes` fails rather than publish one.
- `cliff.toml`'s `tag_pattern` scopes each release's notes to that release alone: it is three numeric fields and nothing else, so a prerelease tag (`-rcN`, `-betaN`) never becomes a range boundary and its commits fold into the following release's section instead of getting a page of their own. `changelog-release` (which `release:notes` runs through `release-page`) pairs this with an explicit `PREV..VERSION` range, where `PREV` is the nearest release predecessor tag (`git describe --exclude='*-*'`, the same pattern in glob form), rather than an unbounded `--tag`. `release:notes` and `docs:publish` match the same pattern, so a prerelease publishes to both registries with no Release page and no documentation. `make check-release-notes` (`scripts/check-release-notes.sh`, run as part of `lint-policy` / `verify:policy`) is the regression guard: it renders every release tag's range plus the pre-tag preview and asserts each yields exactly one `## [` heading. Mirror the pattern wherever a tag is classified; a denylist of prerelease spellings is what let `-beta` through before.
- Before tagging a release, run `make changelog-release VERSION=vX.Y.Z` locally to preview the changelog the GitLab Release page will carry -- the render contains exactly one section -- and `make release-page VERSION=vX.Y.Z SUMMARY=<file>` for the whole page, with the release merge request's summary in that file. Bad commit subjects can be fixed on the source branch and re-merged before the tag is cut.

## Local overrides

Personal, repository-specific configuration goes in `AGENTS.local.md` (gitignored). It is
imported below and silently skipped for collaborators who do not have one.

@AGENTS.local.md
