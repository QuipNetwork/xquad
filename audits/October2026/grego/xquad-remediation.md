# Grego audit, October 2026: Remediation in `xquad`

This file records how `xquad` answers each finding in `xquad-applicable.md`.
All 6 applicable findings are fixed in the `xqvm` crate. Every fix is in
release v0.7.0.

## Basis

| Item | Value |
|---|---|
| Scans | GregoAI wp-1 (2026-11-09) and wp-3 (2026-11-09) |
| Audited pin | `1e40da3` on `audit-october-2026`, tag `v0.4.0` |
| Remediation branch | `grego-audit-October2026-remediation` |
| Remediation merge | `7be3219`, which merges !268 at head `cde96a6` |
| Release | v0.7.0. `cde96a6` merges `release/v0.7.0` into `main` |

The fixes reached `main` through `dev` and the releases v0.6.0 and v0.7.0. The
remediation branch merges the v0.7.0 release commit, so every commit keeps
its hash from `main`. The release also carries the other work between v0.4.0
and v0.7.0. The analysis compared each finding with the commits between
`v0.4.0` and `v0.7.0`.

## Findings

Each commit identifier is a commit on the remediation branch.

| Finding | Commit | Remediation |
|---|---|---|
| W1-003 | `789d9d6`, `864d14f` | Fixed. The register merge treats `Unset` as the bottom of the lattice, so the merge is monotone and the solver always finishes. The solver also has a work budget and fails with `AnalysisBudgetExceeded` when the budget runs out. A dead loop closer is accepted, and a missing fact fails closed. Released in v0.6.0.<br><br>Not taken: patch releases of 0.4.x and 0.5.x. The chain moved to the 0.6 line, and `pallet-xqvm` no longer runs the register analysis at `store_program`. |
| W1-008 | `3775c62` | Fixed for the CPU flavor, before the scan. The interpreter reads bytecode through a cursor with no label table, so a run does no label work before its first step. Released in v0.4.2. The permanent-data flavor is in `pallet-xqvm` in `quip-validator`. |
| W1-011 | `9126c9e`, `e025e90`, `3aecdfa`, `41090ae` | Fixed as recommended. The new `JumpSpanPhase` rejects a jump whose target is in a different loop body, in either direction, with `JumpAcrossLoopBoundary`. The default checker runs the phase. A differential test, a seeded generator, and an interval oracle cover it. Released in v0.6.0.<br><br>Not taken: patch releases of 0.4.x and 0.5.x, for the same reason as W1-003. |
| W1-013 | `656b28b` | Fixed. `ENERGY` reads the sample in place and makes no copy, so a run can no longer hold twice its memory limit. Released in v0.6.0. |
| W1-014 | `140304e`, `fa40d0d`, `cf1201c`, `1609d8c` | Fixed. The register checks separate reachability from the top of the register lattice, and block analysis stops at the first terminator. An unreachable block after an unconditional jump is skipped. Regression vectors cover both the false accept and the false reject. Released in v0.6.0. |
| W3-008 | `687838e`, `7684cf0`, `2d32ea6`, `d7f48d0`, `3dc88e0`, `97f13bf` | Fixed. A model lookup in `GETLINE` and `GETQUAD` costs 6 steps. An indexed vec read costs 2 steps, and an indexed write costs 3 steps. A grid scan of a model pays at least one model lookup. The new constants come from the validator's dependent-chain and scattered-write benchmarks, with a 25% margin. `spec/xqvm/METERING.md` records the calibration. Released in v0.7.0 through !256. |

## Users of the library

`quip-validator` pins `xqvm` `=0.7.0` from crates.io on its grego remediation
branch (`quip-validator` !178). Its grego stack first pinned `4f6fa85`, a
review revision of !256 that lacks `97f13bf`.
