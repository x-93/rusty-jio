# Rusty Jio

`rusty-jio` is a Rust implementation of the Jio BlockDAG full node, networking stack, wallet, and post-quantum cryptographic protocol.

Built on Rust Edition 2024 (MSRV `1.85`) with `#![forbid(unsafe_code)]` enforced workspace-wide, `rusty-jio` combines a high-throughput BlockDAG consensus engine (GHOSTDAG) with post-quantum-ready cryptography (`BLAKE3`, `QuHash`, `ML-DSA-65`, and `SLH-DSA-128s`).

---

## Key Features & Cryptographic Architecture

- **BlockDAG Consensus (`consensus`, `consensus/core`)**
  - GHOSTDAG block ordering.
  - Interval-tree Reachability with automatic reindexing (`ReachabilityTree` / `ReachabilityInquirer`).
  - Dynamic DAA difficulty adjustment, past-median-time validation, non-malleable transaction IDs, $O(N)$ `SigHashReusedValues`, and KIP-0009/PQ storage mass calculation.
- **Epoch-Seeded HeavyHash PoW (`consensus/pow`)**
  - 4 MiB `EpochScratchpad` + rank-verified GF(16) `HeavyHash` (`State::with_epoch`), canonical compact target encoding (`Uint256::compact_target_bits` / `Uint256::from_compact_target_bits`), and multi-level block level calculation.
- **Post-Quantum UTXO Set Commitment (`crypto/quhash`)**
  - `QuHash` authenticated FIFO queue commitment backed by domain-separated `BLAKE3` (`QuHashElementHash`, `QuHashChainHash`, `QuHashFinalizeHash`) with worst-case $O(1)$ updates, bounded $2n$ queue length under adversarial churn, and verifiable IBD snapshots (`QuHashSnapshot`) without discrete-log assumptions.
- **Post-Quantum Signatures & Addresses (`crypto/txscript`, `crypto/addresses`, `wallet/keys`)**
  - Hybrid Schnorr (`k256`) + NIST `ML-DSA-65` (`ml-dsa`) and `SLH-DSA-128s` (`slh-dsa`) signature verification, hash-locked 32-byte `PubKeyHashPQ` addresses, and hardened `gen2_pq` HD key derivation.
- **Networking, Indexing, Mining & RPC (`components/*`, `protocol/*`, `indexes/*`, `mining`, `rpc/*`)**
  - Persistent peer `AddressManager` & ban list, `ConnectionManager` with slot limits and exponential backoff, and `ConsensusManager`.
  - Framed Borsh P2P (`ProtocolVersion::V5` / `V6`) handshake, block/tx relay, and IBD flows.
  - Persistent `UtxoIndex` + circulating supply tracking, fee-rate-prioritized `Mempool` + block template builder, bounded `NotificationHub`, `RpcCoreService`, framed gRPC (`jio-grpc-*`), and Borsh/JSON wRPC (`jio-wrpc-*`).

---

## Building from Source

### Prerequisites

- **Rust**: `1.85` or newer (see [rust-toolchain.toml](rust-toolchain.toml))
- **Cargo** (included with `rustup`)

### Build & Run Tests

```bash
git clone https://github.com/x-93/rusty-jio.git
cd rusty-jio

# Check formatting, build all targets, and run clippy
cargo fmt --all --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings

# Run the full 51-crate workspace test suite
cargo test --workspace
```

---

## Running a Node (`jiopad`)

Run the `jiopad` node binary directly with Cargo:

```bash
# Start on mainnet (default) with UTXO index enabled
cargo run --bin jiopad -- --utxoindex

# Start on devnet or testnet with a custom wRPC listen address
cargo run --bin jiopad -- --devnet --rpc-listen 127.0.0.1:17110
```

Available flags:

| Flag | Description |
| --- | --- |
| `--devnet` / `--testnet` / `--simnet` | Select target network (defaults to mainnet) |
| `--utxoindex` / `--no-utxoindex` | Enable or disable the script-indexed UTXO store |
| `--rpc-listen <ADDR>` | Bind address for the wRPC server (default `127.0.0.1:17110`) |
| `--health-listen <ADDR>` | Optional HTTP liveness endpoint for deployment health checks |
| `-h`, `--help` | Print CLI usage |
| `-V`, `--version` | Print version |

---

## CLI, Wallet, Simulator & Stress Tools

- **Node & Wallet CLI (`jio-cli`)**:
  ```bash
  # Interactive shell (REPL)
  cargo run --bin jio-cli -- --rpc 127.0.0.1:17110

  # Node & DAG queries
  cargo run --bin jio-cli -- help
  cargo run --bin jio-cli -- info
  cargo run --bin jio-cli -- dag
  cargo run --bin jio-cli -- supply
  cargo run --bin jio-cli -- reward
  cargo run --bin jio-cli -- halving
  cargo run --bin jio-cli -- fee-estimate
  cargo run --bin jio-cli -- mempool
  cargo run --bin jio-cli -- peers
  cargo run --bin jio-cli -- block <BLOCK_HASH>
  cargo run --bin jio-cli -- tx <TX_HASH>

  # Wallet & transactions
  cargo run --bin jio-cli -- address
  cargo run --bin jio-cli -- wallet create devnet.wallet mypass devnet
  cargo run --bin jio-cli -- wallet open devnet.wallet mypass
  cargo run --bin jio-cli -- balance <ADDRESS>
  cargo run --bin jio-cli -- utxos <ADDRESS>
  cargo run --bin jio-cli -- send devnet.wallet mypass <TO_ADDR> <AMOUNT_SOMPI> [FEE_SOMPI]
  ```
- **Native Wallet (`jio-wallet-native`)**:
  ```bash
  # Generate a new random devnet wallet (outputs address, hex seed, and 33-word phrase)
  cargo run --bin jio-wallet-native -- keygen --devnet

  # Save an encrypted wallet file and unlock it later
  cargo run --bin jio-wallet-native -- keygen --devnet --password mypass --out devnet.wallet
  cargo run --bin jio-wallet-native -- open --wallet devnet.wallet --password mypass

  # Re-derive from an existing 33-word recovery phrase or 64-hex seed
  cargo run --bin jio-wallet-native -- keygen --devnet --phrase "<33-WORDS>"
  cargo run --bin jio-wallet-native -- keygen --devnet --seed <64-HEX>
  ```
- **BlockDAG Simulator (`jio-simpa`)**:
  ```bash
  cargo run --bin jio-simpa -- 5
  ```
- **Transaction Stress Generator (`jio-rothschild`)**:
  ```bash
  cargo run --bin jio-rothschild -- 10
  ```

---

## Workspace Structure (51 Crates)

| Domain | Crates |
| --- | --- |
| **Node & Daemon** | `jiopad`, `daemon` |
| **Consensus** | `consensus`, `consensus/core`, `consensus/pow`, `consensus/notify`, `consensus/client`, `consensus/wasm` |
| **Cryptography** | `crypto/hashes`, `crypto/merkle`, `crypto/quhash`, `crypto/addresses`, `crypto/txscript`, `crypto/txscript/errors` |
| **Storage & Core** | `core`, `database`, `math`, `utils`, `utils/alloc`, `utils/tower` |
| **Indexing & Mining** | `notify`, `indexes/core`, `indexes/utxoindex`, `indexes/processor`, `mining`, `mining/errors` |
| **P2P & Components** | `components/addressmanager`, `components/connectionmanager`, `components/consensusmanager`, `protocol/p2p`, `protocol/flows` |
| **RPC** | `rpc/core`, `rpc/macros`, `rpc/service`, `rpc/grpc/core`, `rpc/grpc/server`, `rpc/grpc/client`, `rpc/wrpc/server`, `rpc/wrpc/client`, `rpc/wrpc/proxy` |
| **Wallet** | `wallet/bip32`, `wallet/keys`, `wallet/core`, `wallet/pskt`, `wallet/native` |
| **Telemetry & Tools** | `metrics/core`, `metrics/perf_monitor`, `cli`, `simpa`, `rothschild`, `testing/integration` |

---

## License

`rusty-jio` is licensed under the **MIT License** — see [Cargo.toml](Cargo.toml).

