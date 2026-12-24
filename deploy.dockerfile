# Minimal runtime image for the jiopad node for RunOnFlux deployment.
FROM rust:1-bookworm AS builder

WORKDIR /app
COPY . .

RUN cargo build --release --bin jiopad

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/jiopad /usr/local/bin/jiopad

RUN mkdir -p /data
VOLUME ["/data"]

# 16211: HTTP health, 17110: wRPC, 17111: P2P, 17112: gRPC
EXPOSE 16211 17110 17111 17112

ENTRYPOINT ["jiopad"]
CMD ["--devnet", "--utxoindex", "--appdir", "/data", "--rpc-listen", "0.0.0.0:17110", "--p2p-listen", "0.0.0.0:17111", "--grpc-listen", "0.0.0.0:17112", "--health-listen", "0.0.0.0:16211"]
