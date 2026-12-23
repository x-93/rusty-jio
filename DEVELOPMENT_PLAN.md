# Rusty Jio — Missing Files & Development Plan

This document maps the remaining gaps between the current `rusty-jio` workspace and the target repository architecture, organized into five prioritized execution phases.

---

## Current Baseline (Already Implemented)

- **Node & Consensus**: `jiopad`, `daemon`, `consensus`, `consensus/core`, `consensus/pow`, `consensus/notify`, `consensus/client`, `components/*`, `database`, `math`
- **Cryptography**: `crypto/addresses` (PQ `PubKeyHashPQ` + `bech32`), `crypto/hashes`, `crypto/merkle`, `crypto/quhash`, `crypto/txscript`, `crypto/txscript/errors`
- **Networking & Mining**: `protocol/p2p`, `protocol/flows`, `mining`, `mining/errors`, `miner` (`jio-miner`), `notify`, `indexes/*` (`utxoindex`)
- **RPC**: `rpc/core`, `rpc/macros`, `rpc/service`, `rpc/grpc/{core, client, server}`, `rpc/wrpc/{client, proxy, server}` (single-frame request/response)
- **Wallet & Tools**: `wallet/bip32`, `wallet/core`, `wallet/keys`, `wallet/native` (`jio-wallet-native`), `wallet/pskt`, `cli` (`jio-cli`), `simpa`, `rothschild`, `apps/jioscan`, `apps/jioscan-rs`, `apps/jgi`

---

## Phase 1 — Core Runtime, wRPC Streaming & Missing RPC Ops

> **Goal:** Eliminate polling in `jioscan` and `jio-miner`, enable arbitrary tx lookup, and support persistent multiplexed wRPC sessions.

### 1.1 `rpc/core` & `rpc/service`
- [ ] Add `rpc/core/src/api/connection.rs`, `rpc/core/src/api/ctl.rs`, `rpc/core/src/api/notifications.rs`
- [ ] Add `rpc/core/src/notify/{channel.rs, collector.rs, connection.rs, mod.rs, mode.rs}`
- [ ] Add missing RPC operations to `RpcApiOps` (`rpc/core/src/api/ops.rs`) and `RpcCoreService` (`rpc/service/src/lib.rs`):
  - [ ] `GetBlocks { low_hash, include_blocks, include_transactions }`
  - [ ] `GetVirtualChainFromBlock { start_hash, include_accepted_transaction_ids }`
  - [ ] `GetTransaction` / `GetMempoolEntry` (lookup by `tx_id` without requiring `blockHash`)
  - [ ] `GetBlockReward` / `GetHalving` (or `GetNetworkParams` exposing `BPS`, subsidy, halving DAA score)
  - [ ] Push notifications: `NotifyBlockAdded`, `NotifyNewBlockTemplate`, `NotifyVirtualChainChanged`, `NotifyUtxosChanged`, `NotifyVirtualDaaScoreChanged`, `NotifySinkBlueScoreChanged`
- [ ] Populate `block_hash`, `timestamp`, and `transaction` in `GetTransactionsByAddresses` (`rpc/service/src/converter/index.rs`)

### 1.2 `rpc/wrpc/server`, `rpc/wrpc/client` & `rpc/macros`
- [ ] Upgrade `rpc/wrpc/server/src/` from single-frame `serve_one` (`lib.rs`) to multiplexed long-lived connections + subscriptions:
  - [ ] `address.rs`, `collector.rs`, `connection.rs`, `error.rs`, `result.rs`, `router.rs`, `server.rs`, `service.rs`
- [ ] Expand `rpc/wrpc/client/src/` with auto-reconnect and notification streams:
  - [ ] `client.rs`, `error.rs`, `imports.rs`, `node.rs`, `parse.rs`, `prelude.rs`, `resolver.rs`, `result.rs`, `Resolvers.toml`
- [ ] Add `rpc/wrpc/examples/{simple_client, subscriber}`
- [ ] Add `rpc/macros/src/wrpc/{client.rs, server.rs, wasm.rs}` and `rpc/macros/src/grpc/{mod.rs, server.rs}`

### 1.3 `rpc/grpc`
- [ ] Add `rpc/grpc/core/proto/{messages.proto, rpc.proto}`
- [ ] Add `rpc/grpc/client/src/resolver/{id.rs, matcher.rs, mod.rs, queue.rs}`
- [ ] Add `rpc/grpc/server/src/request_handler/{factory.rs, handler.rs, handler_trait.rs, interface.rs, method.rs, mod.rs}`

---

## Phase 2 — Wallet Core, BIP-39 Mnemonics, PSKT & Persistent Storage

> **Goal:** Upgrade `wallet/*` from single-shot keygen to persistent encrypted HD accounts, UTXO tracking, and multi-stage transaction building.

### 2.1 `wallet/bip32`
- [ ] Add BIP-39 mnemonic support: `wallet/bip32/src/mnemonic/{bits.rs, language.rs, mod.rs, phrase.rs, seed.rs, words/english.txt}`
- [ ] Modularize key types: `address_type.rs`, `attrs.rs`, `child_number.rs`, `derivation_path.rs`, `error.rs`, `prefix.rs`, `private_key.rs`, `public_key.rs`, `result.rs`, `types.rs`, `xkey.rs`, `xprivate_key.rs`, `xpublic_key.rs`

### 2.2 `wallet/pskt`
- [ ] Split `wallet/pskt/src/lib.rs` into:
  - [ ] `bundle.rs`, `convert.rs`, `error.rs`, `global.rs`, `input.rs`, `output.rs`, `pskt.rs`, `role.rs`, `utils.rs`
- [ ] Add `wallet/pskt/examples/multisig.rs`

### 2.3 `wallet/core`
- [ ] Split `wallet/core/src/lib.rs` into modular subsystems:
  - [ ] `account/`: `descriptor.rs`, `kind.rs`, `pskb.rs`, `variants/{bip32.rs, bip32watch.rs, keypair.rs, legacy.rs, multisig.rs, resident.rs, watchonly.rs}`
  - [ ] `storage/`: `account.rs`, `address.rs`, `binding.rs`, `hint.rs`, `id.rs`, `interface.rs`, `metadata.rs`, `storable.rs`, `keydata/*`, `local/{cache.rs, collection.rs, interface.rs, payload.rs, storage.rs, streams.rs, wallet.rs, transaction/fsio.rs}`, `transaction/*`
  - [ ] `tx/`: `consensus.rs`, `fees.rs`, `mass.rs`, `payment.rs`, `generator/{iterator.rs, pending.rs, settings.rs, signer.rs, stream.rs, summary.rs, test.rs}`
  - [ ] `utxo/`: `balance.rs`, `binding.rs`, `context.rs`, `iterator.rs`, `outgoing.rs`, `pending.rs`, `processor.rs`, `reference.rs`, `scan.rs`, `settings.rs`, `stream.rs`, `sync.rs`, `test.rs`
  - [ ] `api/`: `message.rs`, `traits.rs`, `transport.rs`
  - [ ] `cryptobox.rs`, `derivation.rs`, `deterministic.rs`, `encryption.rs`, `events.rs`, `factory.rs`, `rpc.rs`, `settings.rs`

### 2.4 `wallet/macros` & `wallet/keys`
- [ ] Create `wallet/macros` crate (`Cargo.toml`, `src/{handler.rs, lib.rs, wallet/{client.rs, server.rs, wasm.rs}}`) and add to workspace `Cargo.toml`
- [ ] Add legacy derivation modules if needed: `wallet/keys/src/derivation/{gen0, gen1}`

---

## Phase 3 — Full Interactive CLI (`cli/`)

> **Goal:** Expand `jio-cli` into a full interactive node, miner, and wallet shell.

- [ ] Add dispatcher & UI plumbing: `cli/src/{cli.rs, error.rs, helpers.rs, imports.rs, matchers.rs, notifier.rs, notifier.css, result.rs, utils.rs, extensions/transaction.rs}`
- [ ] Implement `cli/src/modules/`:
  - [ ] Wallet & accounts: `wallet.rs`, `account.rs`, `address.rs`, `import.rs`, `export.rs`, `select.rs`, `list.rs`, `details.rs`
  - [ ] Transactions: `send.rs`, `transfer.rs`, `sweep.rs`, `create-unsigned-tx.rs`, `sign.rs`, `broadcast.rs`, `pskb.rs`, `estimate.rs`, `history.rs`, `message.rs`
  - [ ] Node & network: `connect.rs`, `disconnect.rs`, `network.rs`, `node.rs`, `rpc.rs`, `server.rs`, `start.rs`, `stop.rs`, `ping.rs`, `miner.rs`, `monitor.rs`, `metrics.rs`, `settings.rs`, `theme.rs`, `track.rs`, `guide.rs`, `guide.txt`
- [ ] Implement `cli/src/wizards/{account.rs, import.rs, mod.rs, wallet.rs}`

---

## Phase 4 — WASM SDK & JS/TS Bindings

> **Goal:** Expose `rusty-jio` cryptography, wRPC client, PSKT, and wallet APIs to Node.js, browsers, and `jioscan`.

- [ ] Add per-crate WASM bindings:
  - [ ] `rpc/core/src/wasm/{convert.rs, message.rs, mod.rs}`
  - [ ] `rpc/wrpc/wasm/` (`Cargo.toml`, `build-node`, `build-web`, `nodejs/`, `web/`, `src/{client.rs, imports.rs, lib.rs, notify.rs, resolver.rs}`)
  - [ ] `crypto/txscript/src/wasm/{builder.rs, mod.rs, opcodes.rs}`
  - [ ] `wallet/core/src/wasm/*`, `wallet/pskt/src/wasm/*`, `wallet/wasm/`
- [ ] Create top-level `wasm/` SDK crate:
  - [ ] `wasm/Cargo.toml`, `wasm/src/{lib.rs, version.rs}`, `wasm/core/`
  - [ ] `wasm/build-{docs, node, node-dev, release, web, web-dev}`
  - [ ] `wasm/npm/{package.json, index.js, README.md, LICENSE}`
  - [ ] `wasm/examples/{nodejs/{javascript, typescript}, web, browser-extension}`

---

## Phase 5 — Integration Tests, Benchmarks, Tooling & CI/CD

> **Goal:** Automated workspace verification, cross-platform checks, and production container builds.

- [ ] Expand `testing/integration/`:
  - [ ] `src/common/{args.rs, client.rs, client_notify.rs, daemon.rs, listener.rs, mod.rs, utils.rs}`
  - [ ] `src/tasks/` (`daemon.rs`, `memory_monitor.rs`, `stat_recorder.rs`, `block/*`, `notify/*`, `subscription/*`, `tx/*`)
  - [ ] `testdata/{dags/dag0..dag5.json, reachability/*.json.gz}`
  - [ ] Test suites: `consensus_pipeline_tests.rs`, `daemon_integration_tests.rs`, `rpc_tests.rs`, `mempool_benchmarks.rs`, `subscribe_benchmarks.rs`
- [ ] Add root scripts & packaging:
  - [ ] `check`, `check.ps1`, `test`, `deploy.dockerfile`
  - [ ] `musl-toolchain/{build.sh, preset.sh}`
  - [ ] `docs/testnet11.md`
  - [ ] `.github/workflows/{ci.yaml, deploy.yaml}` and `.github/ISSUE_TEMPLATE/{bug_report.md, feature_request.md}`
