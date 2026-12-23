# Multi-stage build for rusty-jio (jiopad, jio-miner, jio-cli, jio-wallet-web)
FROM rust:1.85-bookworm AS builder

WORKDIR /app
COPY . .

RUN cargo build --release --bin jiopad --bin jio-miner --bin jio-cli --bin jio-wallet-native --bin jio-wallet-web

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/jiopad /usr/local/bin/jiopad
COPY --from=builder /app/target/release/jio-miner /usr/local/bin/jio-miner
COPY --from=builder /app/target/release/jio-cli /usr/local/bin/jio-cli
COPY --from=builder /app/target/release/jio-wallet-native /usr/local/bin/jio-wallet-native
COPY --from=builder /app/target/release/jio-wallet-web /usr/local/bin/jio-wallet-web

RUN mkdir -p /data
VOLUME ["/data"]

# 17110: wRPC, 17111: P2P, 17112: gRPC, 8085: jio-wallet-web
EXPOSE 17110 17111 17112 8085

ENTRYPOINT ["jiopad"]
CMD ["--devnet", "--utxoindex", "--appdir", "/data", "--rpc-listen", "0.0.0.0:17110", "--p2p-listen", "0.0.0.0:17111", "--grpc-listen", "0.0.0.0:17112"]
