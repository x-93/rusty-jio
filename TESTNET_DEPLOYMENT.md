# Public JioPad Testnet Deployment

The container defaults to JioPad Testnet 10. Use `--testnet11` only when every node is meant to join Testnet 11. These are JioPad networks and cannot connect to Kaspa's testnet.

## Node ports and storage

- P2P: TCP `16211`. Publish this port for peer traffic.
- Health: HTTP `16212`. Keep this reachable by the platform health check.
- Node data: mount persistent storage at `/data` on every Flux app.
- wRPC and gRPC listen on `17110` and `17112`. Publish them only if you intend to offer public RPC access.

## Bootstrap peers

With `JIOPAD_BOOTSTRAP_PEERS` empty, the node resolves the DNS seeders configured for its selected testnet and retries discovery every 60 seconds. Those addresses are already listed in the network parameters. Confirm that they are the intended JioPad testnet before relying on them.

For a bootstrap node that should accept inbound peers without contacting the built-in seeders, set `JIOPAD_DISABLE_DNS_SEEDING=true`. This is useful for the first node in a manually bootstrapped deployment.

To use your own bootstrap nodes, give each one a stable public hostname that resolves to it and accepts TCP connections on port `16211`. Set the explicit bootstrap list on joining nodes; this overrides DNS seeding. For example:

```text
JIOPAD_BOOTSTRAP_PEERS=seed1.example.net:16211
```

The value accepts a comma-separated list of `host:port` entries. New nodes should list both bootstrap hostnames when available:

```text
JIOPAD_BOOTSTRAP_PEERS=seed1.example.net:16211,seed2.example.net:16211
```

`--connect host:port` can be used instead of the environment variable. Explicit hostnames are resolved at startup; restart the app after changing a record. Nodes retry configured peers after a connection closes.

Use at least two bootstrap nodes on separate hosts or providers. Keep their network version identical. Configure miners to connect to the bootstrap peers too; bootstrap nodes alone do not produce blocks. Set `JIOPAD_MINE=true` on one dedicated testnet miner to enable CPU mining. Avoid enabling mining on every bootstrap app unless you intend to allocate CPU to each one.

## Flux settings

For each app, set the container port to the P2P port `16211`, add `16212` for HTTP health, and configure a persistent folder mounted at `/data`. Add the bootstrap peer list as the `JIOPAD_BOOTSTRAP_PEERS` environment variable. For the first app, set `JIOPAD_DISABLE_DNS_SEEDING=true`; later apps use the first app's hostname, then new nodes use both stable hostnames. Set `JIOPAD_MINE=true` on the dedicated miner app.

For a separate, isolated testnet, use a new network ID/genesis configuration and its own DNS seeders. Testnet 10 and Testnet 11 are shared network identities; nodes using the same version are expected to join the same chain.

