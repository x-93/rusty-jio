# Consensus Module Improvement & Wiring Plan (`consensus/`)

## Current Audit Summary

`ConsensusEngine` ([consensus/src/consensus/mod.rs](consensus/src/consensus/mod.rs)) currently performs header validation, PoW, GHOSTDAG, Reachability, `resolve_mergeset_utxos`, `QuHash`, and `VirtualState` updates inline inside `submit_block`. Many modular files across `consensus/src/{consensus, model, pipeline, processes}` exist as 2–19 line stubs that are not yet wired into a staged pipeline.

---

## Phase A — Storage, Cache Policy & Model Services

**Goal:** Decouple store ownership and lock-safe DAG service wrappers from `ConsensusEngine::new`.

1. **`consensus/src/consensus/cache_policy_builder.rs` & `storage.rs`**
   - Implement `CachePolicyBuilder` (configurable cache sizes per store for mainnet/devnet/low-RAM).
   - Move the 14 `Db*Store` fields (`headers`, `statuses`, `relations`, `reachability`, `ghostdag`, `tips`, `block_txs`, `acceptance_data`, `utxo_diffs`, `utxo_commitments`, `utxo_set`, `virtual_state`, `selected_chain`, `pruning`) into `ConsensusStorage`.
2. **`consensus/src/model/services/{mod, reachability, relations, statuses}.rs`**
   - Implement `MTReachabilityService`, `MTRelationsService`, and `StatusesService` wrapping the underlying stores for concurrent read access by pipeline stages.
3. **`consensus/src/consensus/services.rs`**
   - Populate `ConsensusServices` to bundle `GhostdagManager`, `WindowManager`, `PastMedianTimeManager`, `DifficultyManager`, `PruningPointManager`, and `ReachabilityService`.
4. **`consensus/src/model/stores/pruning_utxoset.rs` & `consensus/src/consensus/utxo_set_override.rs`**
   - Implement pruning-point UTXO set snapshot persistence and `utxo_set_override` for fast IBD sync.

---

## Phase B — Staged Block Processing Pipeline (`consensus/src/pipeline/`)

**Goal:** Replace the monolithic `submit_block` path with staged, dependency-ordered processors.

1. **`pipeline/deps_manager.rs`**
   - Track in-flight block hashes and missing-parent dependencies so out-of-order blocks wait instead of failing immediately with `MissingParent`.
2. **`pipeline/header_processor/` (`mod.rs`, `processor.rs`, `pre_ghostdag_validation.rs`, `pre_pow_validation.rs`, `post_pow_validation.rs`)**
   - Stage 1 (`pre_pow_validation`): version, timestamp, parent count, DAA/bits target check.
   - Stage 2 (PoW): `EpochScratchpad` + `HeavyHash` validation.
   - Stage 3 (`pre_ghostdag_validation` + `post_pow_validation`): past-median-time, GHOSTDAG ordering, Reachability insertion, header status update (`StatusHeaderOnly` / `StatusInvalid`).
3. **`pipeline/body_processor/` (`mod.rs`, `processor.rs`, `body_validation_in_isolation.rs`, `body_validation_in_context.rs`)**
   - Stage 1 (in isolation): merkle root, coinbase structure, non-UTXO tx checks (`tx_validation_in_isolation.rs`).
   - Stage 2 (in context): block mass budget, coinbase subsidy + fee upper bound, `accepted_id_merkle_root` consistency.
4. **`pipeline/virtual_processor/` (`mod.rs`, `utxo_validation.rs`, `tests.rs`)**
   - Wire `VirtualProcessor` to process UTXO-valid blocks in topological order, run `resolve_mergeset_utxos`, update `VirtualState`, `DbSelectedChainStore`, `DbUtxoSetStore`, and `QuHash`.
5. **`pipeline/pruning_processor/` (`mod.rs`, `processor.rs`) & `pipeline/monitor.rs`**
   - Trigger pruning point advancement when chain depth exceeds `pruning_depth`, and expose queue/stage latency metrics via `monitor.rs`.

---

## Phase C — Consensus Processes (`consensus/src/processes/`)

**Goal:** Complete missing algorithmic processes and wire them into the pipeline and `protocol/flows`.

1. **`processes/past_median_time.rs` & `processes/difficulty.rs`**
   - Wire `WindowManager` (`processes/window.rs`) + DAA/PMT calculations directly into `HeaderProcessor::pre_ghostdag_validation` and `pre_pow_validation`.
2. **`processes/pruning.rs` & `processes/pruning_proof/mod.rs`**
   - Implement finality-depth pruning point selection and pruning-point proof generation/verification for IBD peers.
3. **`processes/sync/mod.rs`, `processes/traversal_manager.rs`, & `processes/relations.rs`**
   - Implement block locator, anticone/mergeset traversal, and missing-block range queries used by `protocol/flows` (`request_block_locator`, `request_ibd_blocks`, `request_pp_proof`).
4. **`processes/transaction_validator/transaction_validator_populated.rs`**
   - Extend signature verification beyond `PubKeyMLDSA` to all script classes (`HybridSecpMlDsa65`, `PubKeySLHDSA`, `ScriptHash`) via `crypto/txscript`.

---

## Phase D — End-to-End Wiring & Verification

1. **Wire `ConsensusEngine` & `ConsensusFactory` (`consensus/src/consensus/{mod.rs, factory.rs, ctl.rs}`)**
   - Route `submit_block` and `validate_and_insert_block` through `HeaderProcessor -> BlockBodyProcessor -> VirtualProcessor -> PruningProcessor`.
   - Implement `ConsensusCtl` (`ctl.rs`) for IBD staging (`utxo_set_override`, `import_pruning_points`).
2. **Wire `consensus/notify` & `components/consensusmanager`**
   - Emit `BlockAdded`, `VirtualChainChanged`, and `SinkBlueScoreChanged` notifications from `VirtualProcessor` to `indexes/processor`, `rpc/service`, and `protocol/flows`.
3. **Verification**
   - Expand `consensus/src/pipeline/virtual_processor/tests.rs` and `consensus/src/consensus/test_consensus.rs` to test out-of-order block submission, reorgs, pruning, and multi-script PQ transactions.
   - Run `cargo test -p jio-consensus -p jio-consensus-core -p jio-consensus-notify`.
