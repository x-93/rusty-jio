# rusty-jio

A Rust implementation of the **Jio** BlockDAG full node, consensus engine, P2P network stack, RPC services, and post-quantum wallet primitives.

> **Language & Toolchain:** Rust `edition = "2024"` · MSRV `1.85.0` · `unsafe_code = "forbid"` · `MIT` License

---

## Highlights

- **GHOSTDAG BlockDAG Consensus:** Implements selected-parent GHOSTDAG ordering, mergeset coloring, reachability, difficulty/work tracking (`Uint192`), and a 426-month deflationary subsidy schedule capped at **21,000,000,000 JIO** (`1 JIO = 100,000,000 sompi`).
- **Post-Quantum Ready Cryptography:**
  - **ML-DSA-65** (`ml-dsa`), **SLH-DSA-SHAKE-128s** (`slh-dsa`), and **Hybrid secp256k1 + ML-DSA-65** (`k256` + `ml-dsa`) signing/verification.
  - **QuHash** (`crypto/quhash`): BLAKE3-backed authenticated FIFO queue set commitment with IBD snapshot verification and a $\le 2n$ queue size bound.
  - **Domain-separated BLAKE3** hashing (`crypto/hashes`) and automatic memory zeroization for secret seeds (`zeroize`).
- **Hardened Full-Node Daemon (`jiopad`):**
  - P2P protocol framing (v5/v6), **wRPC** (JSON / Borsh), **gRPC** server/client, and optional HTTP `/health` endpoint.
  - Incremental length-prefixed frame decoding with bounded initial allocation to mitigate pre-allocation DoS.
  - Cooperative shutdown signal with LIFO service teardown and joined worker threads.
- **Crash-Safe Persistent Storage (`jio-database`):**
  - Thread-safe `DiskStore` backed by an in-memory `BTreeMap`, `sync_data()`-backed append-only WAL (`wal.log`), atomic snapshots (`snapshot.db` + rename + directory sync on Unix), strict snapshot replay, and lenient truncated-WAL-tail recovery.
  - In-memory `MemoryStore` backend for fast testing and `--in-memory` node runs.
- **Strict Workspace Safety Policy:** 51 of 53 workspace crates inherit `[workspace.lints]` enforcing `unsafe_code = "forbid"`, `unused_must_use = "deny"`, and `clippy::all = "warn"` (the two excluded fuzz crates are standalone).

---

## Architecture

```mermaid
flowchart TD
    JIOPAD["jiopad (Node Binary)"] --> CORE["jio-core (Service Orchestrator)"]
    JIOPAD --> DAEMON["jio-daemon (JiopadNode & CPU Miner)"]
    DAEMON --> CM["jio-consensusmanager"]
    DAEMON --> MP["jio-mining (Mempool)"]
    DAEMON --> IDX["jio-index-processor / jio-utxoindex"]
    DAEMON --> NET["jio-p2p / jio-protocol-flows"]
    DAEMON --> CONN["jio-connectionmanager / jio-addressmanager"]
    DAEMON --> RPC["jio-rpc-service (gRPC & wRPC)"]
    CM --> CONS["jio-consensus (GHOSTDAG, Coinbase, Validation)"]
    CONS --> CC["jio-consensus-core & jio-pow"]
    CC --> CRYPTO["jio-hashes / jio-quhash / jio-txscript / jio-addresses"]
    CONS --> DB["jio-database (DiskStore / MemoryStore)"]
    IDX --> DB
    CONN --> DB
```

---

## Workspace Layout

The workspace contains 51 member crates (plus 2 standalone fuzz crates excluded from workspace builds):

| Area | Paths | Responsibility |
| --- | --- | --- |
| **Node & Orchestration** | `jiopad`, `daemon`, `core`, `cli` | `jiopad` full-node binary, embedded `JiopadNode`, service lifecycle, CLI |
| **Consensus** | `consensus`, `consensus/core`, `consensus/pow`, `consensus/notify`, `consensus/client`, `consensus/wasm` | GHOSTDAG manager, reachability, coinbase validation, PoW, network params, WASM/client types |
| **Cryptography** | `crypto/hashes`, `crypto/quhash`, `crypto/txscript`, `crypto/txscript/errors`, `crypto/addresses`, `crypto/merkle` | BLAKE3 domain-separated hashers, QuHash queue commitment, PQ script verification, addresses, Merkle trees |
| **Storage & Primitives** | `database`, `math`, `utils`, `utils/alloc`, `utils/tower` | `KeyValueStore`, `DiskStore`, `MemoryStore`, `Uint192` math, channels, caches, allocator info, RPC counters |
| **Networking & Flows** | `protocol/p2p`, `protocol/flows`, `components/addressmanager`, `components/connectionmanager`, `components/consensusmanager` | Wire framing, v5/v6 handshake, hub, flow routing, peer books, ban list, slot/backoff management |
| **RPC & Telemetry** | `rpc/core`, `rpc/macros`, `rpc/service`, `rpc/grpc/{core,server,client}`, `rpc/wrpc/{server,client,proxy}`, `notify`, `metrics/{core,perf_monitor}` | `RpcApi` trait & dispatch macro, gRPC/wRPC transports, event hub, performance counters |
| **Mining & Indexing** | `mining`, `mining/errors`, `indexes/core`, `indexes/processor`, `indexes/utxoindex` | Mempool, block template support, UTXO index & circulating supply tracking |
| **Wallets & Tooling** | `wallet/{bip32,core,keys,native,pskt}`, `simpa`, `rothschild`, `testing/integration` | HD/PQ key derivation (`gen0`, `gen1`, `gen2_pq`), zeroized `Secret`, native wallet binary, simulators & tests |

### Binary Entry Points

- `jiopad/src/main.rs` — Full-node daemon (`jiopad`)
- `cli/src/main.rs` — Command-line interface (`jio-cli`)
- `wallet/native/src/main.rs` — Native wallet binary
- `simpa/src/main.rs` — Network/DAG simulator
- `rothschild/src/main.rs` — Transaction load generator

---

## Getting Started

### Prerequisites

- Rust toolchain `1.85.0` or newer (stable channel via `rustup`, see [rust-toolchain.toml](rust-toolchain.toml))
- `clippy` and `rustfmt` components (installed via the toolchain manifest)

### Build

```sh
# Debug build
cargo build --workspace

# Release build (jiopad binary)
cargo build --release -p jiopad
```

### Run `jiopad`

By default, `jiopad` starts on **mainnet** with disk persistence in `.jiopad/` and the UTXO index enabled:

```sh
# Start a mainnet node (persistent storage under .jiopad/mainnet)
cargo run --release -p jiopad

# Start a local devnet node in memory with CPU mining and health endpoint
cargo run --release -p jiopad -- \
  --devnet \
  --in-memory \
  --mine \
  --health-listen 127.0.0.1:8080
```

#### `jiopad` CLI Flags

Verified against [jiopad/src/args.rs](jiopad/src/args.rs):

| Flag | Default | Description |
| --- | --- | --- |
| `-h`, `--help` | — | Print usage summary and exit |
| `-V`, `--version` | — | Print version and exit |
| `--devnet` / `--testnet` / `--testnet-11` / `--simnet` | `mainnet` | Select network parameters (`--testnet` = 1 BPS suffix 10; `--testnet-11` = 10 BPS suffix 11) |
| `--netsuffix <N>` | — | Select testnet suffix when combined with `--testnet` (e.g., `10` or `11`) |
| `--utxoindex` / `--no-utxoindex` | enabled | Enable or disable the UTXO index |
| `--in-memory` | disabled | Use `MemoryStore` instead of persistent `DiskStore` |
| `--appdir <PATH>` | `.jiopad` | Data directory for persistent node state (`<appdir>/<network>`) |
| `--rpc-listen`, `--rpclisten-json <ADDR>` | network default | wRPC (JSON) listen address (`127.0.0.1:<port>`) |
| `--rpc-borsh-listen`, `--rpclisten-borsh <ADDR>` | disabled | Optional wRPC (Borsh) listen address (`127.0.0.1:<port>`) |
| `--p2p-listen`, `--listen <ADDR>` | network default | P2P listen address (protocol v5/v6, `127.0.0.1:<port>`) |
| `--grpc-listen`, `--rpclisten <ADDR>` | network default | Kaspa-compatible gRPC (`protowire.RPC/MessageStream`) listen address (`127.0.0.1:<port>`) |
| `--grpc-borsh-listen <ADDR>` | disabled | Optional legacy Borsh-framed gRPC listen address |
| `--health-listen <ADDR>` | disabled | Optional HTTP health server (`GET /` or `GET /health` → `200 OK`) |
| `--connect`, `--addpeer <ADDR>` | none | Dial outbound P2P peer(s) on startup (repeatable) |
| `--mine` | disabled | Enable built-in CPU miner |
| `--mining-address`, `--miningaddr <ADDR>` | derived node address | Payout address passed to `GetBlockTemplate` when `--mine` is enabled (non-empty, `<= 128` bytes) |

Default listen ports use a unique `rusty-jio` range (`26xxx`/`28xxx`, zero overlap with Kaspa) per selected network:

| Network | P2P | gRPC | wRPC (JSON) |
| --- | --- | --- | --- |
| Mainnet (default) | `26111` | `26110` | `28110` |
| Testnet (`--testnet`, `--testnet-11`) | `26211` | `26210` | `28210` |
| Simnet (`--simnet`) | `26511` | `26510` | `28510` |
| Devnet (`--devnet`) | `26611` | `26610` | `28610` |

> **Note:** `deploy.dockerfile` and `docker-compose.yml` use the Kaspa-style 5-port layout (`15210` gRPC `protowire.RPC/MessageStream`, `15211` P2P, `17210` wRPC Borsh, `18210` wRPC JSON, `15212` HTTP `/health`) and expose host RPC/health ports strictly on `127.0.0.1`.

---

## External Miners & Mining Pools

External miners and pool/stratum bridges connect to `jiopad` over either **wRPC (JSON)** (default `127.0.0.1:28110` mainnet, `28210` testnet, `28510` simnet, `28610` devnet) or **gRPC** (`26110`/`26210`/`26510`/`26610`). Always keep RPC bound to `127.0.0.1` or front external miner traffic with a TLS + authenticated proxy.

### Framed wRPC JSON Wire Format

Every TCP request and response uses a **4-byte little-endian `u32` length prefix** followed by UTF-8 JSON (max frame `16 MiB`, persistent connections supported):

```text
[len: u32 LE][utf-8 JSON RpcRequest or RpcResponse]
```

#### 1. `GetBlockTemplate`

Request (`RpcRequest::GetBlockTemplate`):

```json
{"GetBlockTemplate":{"pay_address":"jiotest:...","extra_data":[]}}
```

Response (`RpcResponse::GetBlockTemplate`):

```json
{"GetBlockTemplate":{"block":{"header":{...},"transactions":[...]},"is_synced":true}}
```

#### 2. `SubmitBlock`

Request (`RpcRequest::SubmitBlock`):

```json
{"SubmitBlock":{"block":{"header":{...},"transactions":[...]},"allow_non_daa_blocks":false}}
```

Response (`RpcResponse::SubmitBlock`):

```json
{"SubmitBlock":{"accepted":true,"hash":[...]}}
```

*(Field names verified against [rpc/core/src/model/mod.rs](rpc/core/src/model/mod.rs) and [rpc/core/src/model/block.rs](rpc/core/src/model/block.rs). On error, the server returns `{"Error":"..."}`.)*

### Proof-of-Work Pipeline (`jio-pow`)

When searching for a valid `header.nonce`, external miners evaluate the three-stage PoW defined in [consensus/pow/src/lib.rs](consensus/pow/src/lib.rs):

1. **Stage 1 (`PowMidstate`):** Compute `pre_pow_hash = header.pre_pow_hash()`, initialize `PowMidstate::new(&pre_pow_hash)`, and finalize `(header.timestamp, nonce)` → `stage1`.
2. **Stage 2 (`EpochScratchpad`):** Mix `stage1` through `MEMORY_MIX_ROUNDS` (`16`) sequential data-dependent ARX lookups into the **4 MiB** epoch scratchpad (`2^19` `u64` words generated via BLAKE3-XOF from the epoch seed) → `mixed`.
3. **Stage 3 (`Matrix::heavy_hash`):** Multiply through the `pre_pow_hash`-derived `HeavyHash` matrix and compare little-endian `Uint256::from_le_bytes(pow.as_bytes()) <= Uint256::from_compact_target_bits(header.bits)`.

---

## Development & Verification

```sh
# Lint the entire workspace (zero warnings enforced)
cargo clippy --workspace --no-deps -- -D warnings

# Run tests across core crates
cargo test -p jio-p2p -p jio-wrpc-server -p jio-grpc-core \
  -p jio-daemon -p jiopad -p jio-database \
  -p jio-addressmanager -p jio-connectionmanager \
  -p jio-consensus-core -p jio-consensus -p jio-quhash

# Run full workspace tests
cargo test --workspace

# Format check
cargo fmt --all -- --check
```

---

## Security & Reliability Notes

- **Zero `unsafe`:** `unsafe_code = "forbid"` is set at the workspace root and inherited by all 51 workspace members.
- **Secret Handling:** `jio-wallet-keys` wraps 32-byte seeds in `Secret` deriving `Zeroize` and `ZeroizeOnDrop` with redacted `Debug` output.
- **Bounded Network I/O:** P2P (`32 MiB`), wRPC (`16 MiB`), and gRPC (`16 MiB`) enforce maximum frame sizes and read incrementally (`64 KiB` initial allocation) with socket read/write timeouts and capped concurrent worker slots (`128` for P2P/RPC, `16` for HTTP health).
- **WAL & Snapshot Recovery:** `DiskStore` calls `sync_data()` on every WAL append, keeps `wal` → `entries` lock ordering to match WAL and in-memory commit order, performs atomic snapshot replacement with Unix directory `sync_all()`, rejects corrupted snapshots strictly, and recovers cleanly from incomplete trailing WAL records.

---

## Repository & License

- **Repository:** <https://github.com/x-93/rusty-jio>
- **License:** [MIT](Cargo.toml)
