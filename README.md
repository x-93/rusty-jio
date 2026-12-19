# rusty-jio

A post-quantum-ready BlockDAG cryptocurrency node and protocol workspace written in Rust (Edition 2024, MSRV `1.85`, `#![forbid(unsafe_code)]` workspace-wide).

## Architecture & Security Design

- **Hashing (`crypto/hashes`)**: Domain-separated keyed `BLAKE3` (`TransactionHash`, `TransactionID`, `TransactionSigningHash`, `BlockHash`, `ProofOfWorkHash`, `MerkleBranchHash`, `QuHashElementHash`, `QuHashChainHash`, `QuHashFinalizeHash`, `PersonalMessageSigningHash`, `CovenantID`, `AddressPubKeyHash`).
- **Proof of Work (`consensus/pow`)**: Epoch-seeded 4 MiB `EpochScratchpad` + rank-verified GF(16) `HeavyHash` (`State::with_epoch`), canonical compact target encoding (`target_to_compact` / `compact_to_target`), and multi-level block level calculation.
- **UTXO Set Commitment (`crypto/quhash`)**: Post-quantum `QuHash` authenticated FIFO queue commitment with worst-case $O(1)$ updates, bounded $2n$ queue size under adversarial churn, and verifiable IBD snapshots (`QuHashSnapshot`, zero discrete-log assumptions).
- **Post-Quantum Signatures & Script (`crypto/txscript`, `crypto/addresses`, `wallet/keys`)**: Hybrid Schnorr (`k256`) + NIST `ML-DSA-65` (`ml-dsa`) and `SLH-DSA-128s` (`slh-dsa`) signature verification, hash-locked 32-byte `PubKeyHashPQ` addresses, and hardened `gen2_pq` key derivation.
- **BlockDAG Consensus (`consensus/core`, `consensus`)**: Non-malleable transaction IDs, $O(N)$ `SigHashReusedValues`, KIP-0009/PQ storage mass, interval-tree Reachability with automatic reindexing, GHOSTDAG + DAGKNIGHT Minimal-$k$ Majority Cluster ordering, DAA difficulty adjustment, and UTXO mergeset conflict resolution.
- **Indexing, Mining & Notifications (`indexes/*`, `mining/*`, `notify`)**: Persistent `UtxoIndex` + circulating supply tracking, fee-rate-prioritized `Mempool` and `build_block_template`, and bounded `NotificationHub`.
- **Networking, P2P & RPC (`components/*`, `protocol/*`, `rpc/*`)**: Persistent `AddressManager` (peer store + ban list), `ConnectionManager` (slot limits + exponential backoff), `ConsensusManager`, length-prefixed Borsh P2P (`V5`/`V6`) handshake & relay/IBD flows, `RpcCoreService`, gRPC (`jio-grpc-*`), and Borsh/JSON wRPC (`jio-wrpc-*`).

## Workspace Layout (39 Crates)

| Layer | Crates |
| --- | --- |
| Foundation | `core`, `utils`, `utils/alloc`, `utils/tower`, `math`, `database` |
| Cryptography | `crypto/hashes`, `crypto/merkle`, `crypto/quhash`, `crypto/addresses`, `crypto/txscript`, `crypto/txscript/errors` |
| Consensus | `consensus/core`, `consensus/pow`, `consensus/notify`, `consensus/client`, `consensus/wasm`, `consensus` |
| Indexing & Mining | `notify`, `indexes/core`, `indexes/utxoindex`, `indexes/processor`, `mining/errors`, `mining` |
| Components & P2P | `components/addressmanager`, `components/connectionmanager`, `components/consensusmanager`, `protocol/p2p`, `protocol/flows` |
| RPC | `rpc/core`, `rpc/macros`, `rpc/service`, `rpc/grpc/{core,server,client}`, `rpc/wrpc/{server,client,proxy}` |
| Wallet | `wallet/keys` |

## Build & Verification

```powershell
cargo fmt --all --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## License

MIT — see [LICENSE](LICENSE) if present or workspace manifest metadata (`Cargo.toml`).
