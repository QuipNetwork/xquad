# Aeon audit, October 2026: Remediation in `xquad`

This file records how `xquad` answers each finding in `xquad-applicable.md`.
All 4 applicable findings are fixed. No applicable finding is open.

The fixes are in the xqvm checker, which was named the verifier at the audited
pins. xqvm 0.5.0 already fixed QUIP-19, and the other fixes first shipped in
xqvm 0.6.0.

## Basis

| Item | Value |
|---|---|
| Report | *Quip Chain security audit*, Aeon, v1.1 final, 2026-11-17 |
| Audited pins | `1e40da3` (xqvm 0.4.0) and `a99f7d2` (xqvm 0.5.0) |
| Aeon fix-review head | `4a31c96`, the revision of the fixes that Aeon reviewed. The `quip-validator` remediation pins it and keeps its own remediation record |
| Shipped in | xqvm 0.6.0, except QUIP-19, which xqvm 0.5.0 already fixed. The fixes landed after the verifier was renamed to the checker, so they are new commits that carry the fixes reviewed at `4a31c96` |
| Dependency fixes | `7b3d277`, `5545d5d`, `d22dda3` and `c684158`, first released in xqvm 0.7.0. These are dependency changes carried with the remediation, not fixes for the findings: two advisory bumps, a bump after an upstream yank, and a `deny.toml` exception for RUSTSEC-2026-0620 |

The analysis compared each finding with the 13 commits Aeon reviewed up to
`4a31c96`. The analysis did
not run the test suite.

## Findings

Each commit identifier is a commit on `main`.

| Finding | Commit | Remediation |
|---|---|---|
| QUIP-02 | `140304e`, `789d9d6`, `0c1a5b7` | Fixed as recommended, with an extra work bound. `140304e` computes real CFG reachability and stops using "input equals top" as the test for dead code. `789d9d6` makes the register analysis monotone and gives it a fixed work bound. `0c1a5b7` propagates only the register coordinates that change. The conformance vector `cycle_writing_every_register_terminates` covers the reported program. |
| QUIP-16 | `140304e` | Fixed as recommended. The uninitialized-register check uses the same reachability set, so a `DROP` in dead code no longer causes a rejection. The conformance vector `dead_drop_does_not_poison_live_code` covers the reported program. |
| QUIP-17 | `cb487f4`, `f3b97ee`, `2dc2e21`, `464040b`, `59cb64a` | Fixed by a different method. `cb487f4` bounds both minimum stack-depth walks, which includes the per-loop walk that the report gives as a related instance, and adds the recommended `solve_stack_depth` routine with witness path lengths. `f3b97ee` then replaces the walks in the default checker with one CFG traversal that checks exact stack heights, whose work does not depend on the stack depth, and keeps `solve_stack_depth` for tests only. `2dc2e21` builds the reverse CFG edges without scans. `464040b` and `59cb64a` pin the work bounds and the first-witness diagnostics in tests.<br><br>The verifier weights in `quip-validator` still need a calibration run. QUI-2353 tracks that work. |
| QUIP-19 | `22954ff`, `fa40d0d` | Fixed before the fix review. xqvm 0.5.0 (`22954ff`) keeps the underflow flag across `SCLR`, which closes both parts. `fa40d0d` also stops block analysis at the first terminator, the change the report recommends for part b, and it is the fix for observation O3. The long-term recommendation, one xqvm version for both pallets, is in `quip-validator`. |

## Related changes

The remediation also closes two observations from section 9.1 of the report,
which are not numbered findings:

- O3, block byte ranges that run past a terminator: `fa40d0d`.
- O7, a stack overflow inside one block: `271d5d5`.

## Open work

1. Move `quip-validator` to xqvm 0.6.0 or later, the first release with the
   fixes. The fix review lists this as a release prerequisite.
2. Calibrate the verifier weights in `quip-validator`. QUI-2353 tracks this.
