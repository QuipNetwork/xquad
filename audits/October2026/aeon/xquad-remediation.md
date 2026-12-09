# Aeon audit, October 2026: Remediation in `xquad`

This file records how `xquad` answers each finding in `xquad-applicable.md`.
All 4 applicable findings are fixed. No applicable finding is open.

The fixes are in the xqvm verifier. `quip-validator` pins the fixed revision,
`4a31c96`, and its record is `audits/October2026/aeon/quip-validator-remediation.md`
in that repository.

## Basis

| Item | Value |
|---|---|
| Report | *Quip Chain security audit*, Aeon, v1.1 final, 2026-11-17 |
| Audited pins | `1e40da3` (xqvm 0.4.0) on `audit-october-2026`, and `a99f7d2` (xqvm 0.5.0) |
| Remediation base | `1e40da3` on `audit-october-2026` |
| Remediation branch | `aeon-audit-October2026-remediation` |
| Remediation merges | `a74086d` merges !241, which brings the branch to xqvm 0.5.0 at `a99f7d2`. `a331769` merges !242 at head `4a31c96` |
| Dependency fixes in !241 | `32e048a`, `2a88f86`, `b5be9db` and `fd989a1`, cherry-picked from `7b3d277`, `5545d5d`, `d22dda3` and `c684158` on `main` and `dev` |
| Aeon fix-review head | `4a31c96`, the same commit as the head of !242 |
| Pin in `quip-validator` | `4a31c96` |

The analysis compared each finding with the 13 commits between `a99f7d2` and
`4a31c96`. The analysis did not run the test suite.

## Findings

Each commit identifier is a commit on the remediation branch.

| Finding | Commit | Remediation |
|---|---|---|
| QUIP-02 | `28ace9a`, `85aefe5`, `79f702a` | Fixed as recommended, with an extra work bound. `28ace9a` computes real CFG reachability and stops using "input equals top" as the test for dead code. `85aefe5` makes the register analysis monotone and gives it a fixed work bound. `79f702a` propagates only the register coordinates that change. The conformance vector `audit_all_registers_cycle` covers the reported program. |
| QUIP-16 | `28ace9a` | Fixed as recommended. The uninitialized-register check uses the same reachability set, so a `DROP` in dead code no longer causes a rejection. The conformance vector `audit_all_initialized_drop` covers the reported program. |
| QUIP-17 | `3c68010`, `b7e0fe0`, `163ac84`, `523185f`, `abf710f` | Fixed by a different method. `3c68010` bounds both minimum stack-depth walks, which includes the per-loop walk that the report gives as a related instance. `b7e0fe0` then replaces the walks with one CFG traversal that checks exact stack heights. `163ac84` builds the reverse CFG edges without scans. `523185f` and `abf710f` pin the work bounds and the first-witness diagnostics in tests.<br><br>Not taken: the `solve_stack_depth` routine with witness path lengths. The exact-height traversal makes the work independent of the stack depth, which closes the same issue. The verifier weights in `quip-validator` still need a calibration run. QUI-2353 tracks that work. |
| QUIP-19 | `a99f7d2`, `b8af67a` | Fixed as recommended. xqvm 0.5.0, which !241 brings in, keeps the underflow flag across `SCLR` (part a). `b8af67a` stops block analysis at the first terminator (part b), and it is also the fix for observation O3. The long-term recommendation, one xqvm version for both pallets, is in `quip-validator`. |

## Related changes

The remediation also closes two observations from section 9.1 of the report,
which are not numbered findings:

- O3, block byte ranges that run past a terminator: `b8af67a`.
- O7, a stack overflow inside one block: `10595fb`.

## Open work before a release

1. Publish an xqvm release that contains !242, then replace the git pin in
   `quip-validator`. The fix review lists this as a release prerequisite.
2. Calibrate the verifier weights in `quip-validator`. QUI-2353 tracks this.

The fixes are also ported to `dev` through !247, !248 and !249. Those ports are
new commits with different hashes, so `dev` and this branch hold the same
fixes under different commit identifiers.
