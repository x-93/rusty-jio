# Minimal runtime image for the jiopad node for RunOnFlux deployment.
FROM rust:1-bookworm AS builder

WORKDIR /app
COPY . .

RUN cargo build --release --bin jiopad

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/jiopad /usr/local/bin/jiopad

RUN mkdir -p /data
VOLUME ["/data"]

# 16211: testnet P2P, 16212: HTTP health, 17110: wRPC, 17112: gRPC
EXPOSE 16211 16212 17110 17112

HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
  CMD curl --fail --silent http://127.0.0.1:16212/health || exit 1

ENTRYPOINT ["jiopad"]
CMD ["--testnet", "--utxoindex", "--appdir", "/data", "--rpc-listen", "0.0.0.0:17110", "--p2p-listen", "0.0.0.0:16211", "--grpc-listen", "0.0.0.0:17112", "--health-listen", "0.0.0.0:16212"]

