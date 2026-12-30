# Aeon audit, October 2026: Findings that apply to `xquad`

Source: *Quip Chain security audit*, Aeon, version v1.1 final, dated 2026-11-17
(`quip-chain-audit-v1.1-final.pdf` in this folder).

This file reproduces section 6 of the report for the 4 of 31 findings
that apply to `xquad`. The text is converted from the PDF and keeps the wording of the
report. The PDF is the authoritative copy. Severities describe the audited pins. Statuses
are the results of the fix review of 2026-11-17.

## Applicable findings

| ID | Title | Severity | Status | Why it applies to this repository |
|---|---|---|---|---|
| [QUIP-02](#quip-02) | Register-type verifier never finishes on a reachable all-Any join | High | FIXED (fix review, Appendix E) | Target is `xqvm/src/dataflow/register.rs` in this repository. |
| [QUIP-16](#quip-16) | Dead-code DROP makes the verifier reject a valid program | Informational | FIXED (fix review, Appendix E) | Target is `xqvm/src/dataflow/uninit.rs` in this repository. |
| [QUIP-17](#quip-17) | Negative depth cycle makes verification cost far more than its weight | Medium | FIXED at source; weights to calibrate (fix review, Appendix E) | Target is `xqvm/src/dataflow/bytecode.rs` in this repository, including the related per-loop walk. |
| [QUIP-19](#quip-19) | SCLR erases a recorded stack underflow | Low | FIXED (fix review, Appendix E) | Target is `compute_block_effect` in `xqvm/src/dataflow/bytecode.rs` in this repository. |

## Findings that do not apply

- QUIP-01: Low-slot genesis timestamp makes emission and staking mint decades of rewards.
- QUIP-03: Status change between the target and voter snapshots breaks the desired count.
- QUIP-04: Keyless election winner poisons the historical validator count.
- QUIP-05: Copied historical root rejects a saved proof after the session ends.
- QUIP-06: Nominator exit consumes its unpaid reward page.
- QUIP-07: Validator exit blocks its nominators' era payout.
- QUIP-08: Self-vesting freeze blocks the solver's payout.
- QUIP-09: Stake unbonded after the election snapshot escapes its deferred slash.
- QUIP-10: Fully slashed approved validator stalls the election.
- QUIP-11: Released BABE key binds an equivocation to the wrong owner.
- QUIP-12: Commission raised after the voter snapshot takes the nominator share.
- QUIP-13: Miner-registry v1 to v2 migration strands deposits.
- QUIP-14: Mempool v1 migration strands job reward reserves.
- QUIP-15: open_order_ids decodes every order before applying its limit.
- QUIP-18: quantum-pow v0/v1 storage wipe strands miner deposits.
- QUIP-20: Active key unprovable after one set_keys.
- QUIP-21: Epoch-boundary equivocation proof is built for the wrong session.
- QUIP-22: Reported equivocator keeps BABE authorship.
- QUIP-23: Token wiring skips explicit security pins when defaults match.
- QUIP-24: Peer is set before the receive security config.
- QUIP-25: renounceOwnership leaves an irrevocable endpoint delegate.
- QUIP-26: Reaped winner with a share below the existential deposit reverts settlement.
- QUIP-27: Over-cap expiry bucket stalls settlement for every user.
- QUIP-28: Open order has no per-solver cap and never prunes its solutions.
- QUIP-29: Solver registration takes no deposit.
- QUIP-30: Closed orders and their submissions are never pruned.
- QUIP-31: Omitted BABE VRF segment lets an incumbent grind its future key.

## Detailed findings

<a id="quip-02"></a>

### QUIP-02: Register-type verifier never finishes on a reachable all-Any join

| Field | Value |
|---|---|
| Severity | High |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q21 |
| Target | xquad at 1e40da3, xqvm/src/dataflow/register.rs, RegTypeAnalysis::transfer /check_register_types_with_cfg |
| xqvm version | 0.4.0 and 0.5.0 (the file is identical in both); only the 0.4.0 path in pallet-xqvm is reachable by a signed user today |

**Description.** The register-type verifier in xqvm/src/dataflow/register.rs (RegTypeAnalysis::transfer and check_register_types_with_cfg) uses "incoming state equals the lattice top" as its test for an unreachable block, returning top and skipping the block's writes. The problem is that a genuinely reachable join can also carry all 256 registers at Any, which is byte-for-byte the same value as the lattice top. On a crafted cyclic program where every register is written, the solver cannot tell the reachable all-Any join from a dead block, so the work-list never settles on a fixed point and verification does not return. In testing, a 518-byte program (533 bytes with its container) with four CFG blocks and no static loop depth did not finish within the test's 2 s limit for the 256-register case, while the 255-register control exited immediately. The same inputs fit within the frozen runtime's program and block bounds, and transaction-pool validation does not run the verifier, so the transaction is accepted into the pool. The 0.5.0 copy runs only in the compute mempool at the Root-only register_job_spec, on programs that must first be stored through the 0.4.0 store_program, which hangs first. This is a non-termination (denial-of-service) and compute-beyond-weight defect, not a proof that an unsafe executable program is accepted.

**Severity rationale.** High. A signed store_program transaction from any funded account passes transaction-pool validation, which does not run the verifier, and is charged roughly 11,677,410,095 ps, about 0.7785% of the 1.5 trillion ps normal block limit. Once a block author selects it, its BlockBuilder_apply_extrinsic call did not return for over 30 s in a locally rebuilt frozen runtime (an earlier signed Wasm run at the same pin), while the 255-register control returned a verifier error in 1 ms; the handover test calls the verifier directly with a 2 s limit. This meets the High bullet "temporary halt" for the author that picks it. Reading the node code, the block author checks its deadline only between extrinsics and the transaction stays in every pool, so this may stop block production network wide (Critical); this is not yet shown on a multi-node network, which is the one open item for this finding.

**Exploit scenario.** An attacker encodes a 518-byte program whose CFG forms a cycle that writes all 256 registers, then submits it as a signed store_program transaction. The frozen runtime validates the transaction in the pool without dispatch and without running the verifier, and the bounded shape checks pass because the program fits the program-length and block-count limits. When a block author selects the transaction, BlockBuilder_apply_extrinsic invokes the register-type verifier, whose work-list never converges, and the call does not return for over 30 s. The 255-register control, by contrast, returns a verifier error in 1 ms. Nothing before dispatch can tell the two apart, because the pool never runs the verifier. The handover test calls the verifier directly rather than through a signed transaction and reproduces the hang: the untouched source does not finish within 2 s and prints the VV-BUG-REPRODUCED marker, and the patched source returns a VerifierStackFault in 1 ms.

**Reproduction.**

```sh
cargo test --manifest-path xquad/Cargo.toml -p xqvm --no-default-features --locked --test vv_poc_regtype_oscillation_guarded -- --nocapture --test-threads=1
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-02/.

**Recommendation.**

- Short term: The patch stops using "input equals top" as the reachability test. In xqvm/src/dataflow/register.rs, check_register_types_with_cfg now computes a CFG reachability set by walking successors from the entry block, stores it on RegTypeAnalysis, and has RegTypeAnalysis::transfer (plus the post-solve scan) skip a block only when it is genuinely unreachable rather than when its state happens to equal top. With this change the reachable all-Any join is no longer mistaken for dead code, the solver converges, and the same signed call returns a VerifierStackFault in 1 ms.

<a id="quip-16"></a>

### QUIP-16: Dead-code DROP makes the verifier reject a valid program

| Field | Value |
|---|---|
| Severity | Informational |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | - |
| Target | xquad at 1e40da3, xqvm/src/dataflow/uninit.rs, check_uninit_registers_with_cfg /InitAnalysis::transfer |
| xqvm version | 0.4.0 and 0.5.0 (the file is identical in both) |

**Description.** The uninitialized-register check in xqvm/src/dataflow/uninit.rs (check_uninit_registers_with_cfg and InitAnalysis::transfer) decides whether a block is dead by comparing its incoming state to the lattice top instead of by CFG reachability. On the pinned source, InitAnalysis::transfer applies a block's DROP effects to a node that no live path reaches (lines 144-155), and the scan then treats that dead node's successor as reachable because its before-state differs from top (line 243). The VERIFIER specification defines an unreachable block by the same "entry state equals top" rule, so the code follows the spec's literal rule but not its intent that dead code never causes a rejection. As a result, a DROP on a dead path clears a register's init bit and a later read of that register, also on a dead path, is reported as reading an unset register. The verifier then rejects a program whose only defect is unreachable dead code. This is a false-rejection (completeness) issue: it refuses specially shaped valid programs and shows no attacker gain, fund loss, or state corruption.

**Severity rationale.** Informational. The only effect is that the verifier refuses a program whose sole fault is unreachable code, and the author can store an equivalent program by removing that code. No other user, fund or node is affected. It shares its root cause with QUIP-02: both analyses use "entry state equals top" as the test for dead code, a rule the VERIFIER specification also states.

**Exploit scenario.** A program author submits bytecode whose sole live path stops at the first HALT, followed by an unreachable block sequence that performs Target, DROP on register r0, a JUMP, then Target, LOAD of r0, and a final HALT. Because the dead DROP and LOAD live in separate CFG nodes after the halt, they can never execute. The verifier nonetheless applies the dead DROP, clears the init bit for r0, treats the dead successor as reachable, and reports the dead LOAD as reading an unset register, returning ReadUnsetRegister. The proof-of-concept test calls the verifier directly on raw bytecode, not through a signed store_program, and confirms this: the same DROP/LOAD pair on a live path is correctly rejected, while the dead-code variant is wrongly rejected on the untouched source and accepted after the patch.

**Reproduction.**

```sh
cargo test --manifest-path xquad/Cargo.toml --locked -p xqvm --no-default-features --test vv_poc_xquad_dead_uninit -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-16/.

**Recommendation.**

- Short term: The patch replaces the "before-state equals top" proxy with real CFG reachability. In xqvm/src/dataflow/uninit.rs, check_uninit_registers_with_cfg builds a reachability set by walking successors from the entry block and stores it on InitAnalysis; InitAnalysis::transfer returns top for any block not in that set, and the final scan skips blocks using the set rather than the top comparison. Dead code no longer poisons init bits, so a program whose only fault is unreachable instructions is accepted.

<a id="quip-17"></a>

### QUIP-17: Negative depth cycle makes verification cost far more than its weight

| Field | Value |
|---|---|
| Severity | Medium |
| Status | FIXED at source; weights to calibrate (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q9 |
| Target | xquad at 1e40da3, xqvm/src/dataflow/bytecode.rs, StackDepthAnalysis::transfer /check_stack_depth_with_context |
| xqvm version | 0.4.0 (proven); 0.5.0 uses the same solver (not separately tested) |

**Description.** The stack-depth check in xqvm/src/dataflow/bytecode.rs (StackDepthAnalysis::transfer and check_stack_depth_with_context) runs its minimum-depth analysis through the generic data-flow solver. On a program that contains a decreasing (negative) depth cycle, the solver walks that cycle roughly once per possible stack item before it settles on an underflow result, The min-meet lowers the loop header depth by the cycle's net pop on each lap, so the number of laps equals the entry depth (the number of pushes) and the work is pushes times cycle blocks: quadratic in program size, bounded only by the program-size and block-count limits. The accept-or-reject decision stays correct: the cyclic program is still rejected. The cost, however, is not reflected in the weight charged to the signed call. In a signed Wasm measurement at the pinned runtime, one rejecting store_program call took about 394 ms while being charged about 13.7 ms of weight, about 29x. This is a compute-underpricing (cost) defect, not a soundness or completeness flaw.

**Severity rationale.** Medium ("compute beyond the weight paid"). A signed store_program call that the verifier rejects spends about 394 ms of Wasm execution while it is charged about 13.7 ms of weight, and a block of 103 such calls charged near the normal limit (1.447e12 ps) took 37.6 s to build at the pinned runtime, against 2.1 s for a control. That full block was built by a test harness; a real block author stops adding extrinsics at its deadline, so a real block holds about 10 such calls and takes about 4 s, which every importer repeats. This does not halt the chain, but any user can fill block time at a small fraction of its fee. The handover test itself is native and uses a 250 ms wall-clock threshold; the Wasm numbers come from earlier signed runs at the same pin, one of which logged a Wasm hash mismatch warning.

**Exploit scenario.** A signed bytecode submitter crafts a bounded program that fits the pinned program and block limits, for example about 17,020 bytes made of a long run of pushes feeding a tight cycle whose body decreases the stack depth. The program is submitted as a signed store_program transaction, which is precharged a bounded weight. When the verifier runs, check_stack_depth_with_context iterates the decreasing cycle many times, once per pushed item, before propagating underflow and rejecting the program. The result is verification work that is a large multiple of the charged weight. The proof-of-concept test treats the rejection taking longer than 250 ms as the reproduced bug and confirms the same test fails before the patch and passes after it on frozen source.

**Reproduction.**

```sh
cargo test --manifest-path xquad/Cargo.toml --locked -q -p xqvm --no-default-features --test vv_poc_a9_priority_fix -- --nocapture --test-threads=1
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-17/.

**Recommendation.**

- Short term: The patch adds a dedicated solve_stack_depth routine in xqvm/src/dataflow/bytecode.rs and points check_stack_depth_with_context at it instead of the generic solver. The routine tracks the witness path length to each block and, when a strictly decreasing cycle's witness has visited more blocks than the CFG contains, it concludes a negative cycle is present and propagates Underflow at once rather than iterating once per pushed item. This bounds the work to the CFG size while preserving loop-error precedence and offsets; all 261 xqvm library tests pass with the change.

**Related instance** (not closed by the patch above). The per-loop check in the same file has the same cost pattern, and the patch above does not remove it. Before the underflow scan, check_stack_depth_with_context calls simulate_body once for every RANGE/ITER loop region (lines 595-616). simulate_body (lines 374-411) walks the loop body with the same min-meet rule and puts a block back on its worklist each time its entry depth drops, so a decreasing cycle placed inside a loop body is again walked about once per pushed item, and the walk repeats for each loop that encloses it. On the untouched pin a native test took about 6,946 ms to verify such a program against about 12 ms for a control of equal length. With only the QUIP-17 patch applied it still took about 6,987 ms. With the QUIP-17 patch plus a second small change to the loop-region walk it took about 11 ms and returned the same LoopStackImbalance error, and all 261 xqvm library tests passed with both changes. These are native debug timings from a test that calls the verifier directly. We did not measure this shape through a signed store_program call in the runtime Wasm, where the pallet also limits loop nesting to 32 levels (MaxLoopDepth, runtime/src/configs/mod.rs, line 494), so no weight shortfall is claimed for it. The fix for QUIP-17 should cover both walks: bound the work of simulate_body on a decreasing cycle in the same way as the main solver, and add this program shape to the regression tests. The second change is not part of handover/QUIP-17/fix.patch; Appendix E records the fix review of Quip's QUIP-17 fix, which replaces the depth-proportional work in the stack analysis.

<a id="quip-19"></a>

### QUIP-19: SCLR erases a recorded stack underflow

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q15 |
| Target | xquad at 1e40da3, xqvm/src/dataflow/bytecode.rs, compute_block_effect |
| xqvm version | 0.4.0 only (0.5.0 already fixed) |

**Description.** A stack-clear can erase a stack underflow the verifier has already recorded. The block-effect scan in xqvm/src/dataflow/bytecode.rs (compute_block_effect) tracks a static_underflow flag, and in 0.4.0 every SCLR resets it to false. Two shapes follow:

- Live second SCLR (part-a): SCLR, POP, SCLR, HALT. The POP underflows, but the second SCLR clears the flag, so the verifier returns Ok.
- Dead SCLR after HALT (part-b): SCLR, POP, HALT, SCLR. The scan also continues past HALT, so an unreachable SCLR clears the flag recorded for the live POP.

In both cases the verifier accepts the program, but the VM faults with StackUnderflow on first run. This is a soundness gap: the verifier accepts code the interpreter cannot run, though the VM still faults cleanly.

**Severity rationale.** Low, as a defense-in-depth gap. The verifier accepts a program it should reject, which breaks the store_program promise that an accepted program cannot fail for a reason the verifier covers. The fault is self-inflicted: the VM still detects the underflow at run time and fails the call cleanly, and whoever chose to run the program pays for the failed execute, which is not refunded. Only pallet-xqvm, which uses xqvm 0.4.0, is affected; the compute mempool re-verifies programs with 0.5.0, which keeps static_underflow set across SCLR and has a regression test for this sequence, so it is not exposed. The tests call xqvm verify and Vm::run directly on raw bytes rather than through a signed pallet transaction.

**Exploit scenario.** A submitter stores either sequence above. The 0.4.0 verifier accepts it, and every execution then faults immediately with StackUnderflow. The tests also cover a live-loop variant. A plain underflow with no SCLR is still rejected, and a safe halt is still accepted.

**Reproduction.**

```sh
cargo test --manifest-path xquad/Cargo.toml --locked -p xqvm --no-default-features --test vv_poc_second_sclr_underflow -- --nocapture
cargo test --manifest-path xquad/Cargo.toml --locked -p xqvm --no-default-features --test vv_poc_post_halt_sclr -- --nocapture
```

**Expected:** each fails on the untouched code at the pin, exiting 101 and printing VV-BUG-REPRODUCED. Each passes with its fix.patch. Files: handover/QUIP-19/part-a/, handover/QUIP-19/part-b/.

**Recommendation.**

- Short term: in compute_block_effect, remove the static_underflow = false reset on SCLR (part-a), as 0.5.0 already does, and stop the scan at the first HALT (part-b). With both changes, all 261 xqvm library tests pass.
- Long term: move pallet-xqvm to the same xqvm version as the mempool so the two verifiers cannot drift apart.
