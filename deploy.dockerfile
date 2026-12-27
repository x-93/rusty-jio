# Multi-stage runtime image for the jiopad node (RunOnFlux / Docker Compose).
# Workspace requires Rust 1.85+ (edition 2024); `rust:1-bookworm` tracks stable per rust-toolchain.toml.
FROM rust:1-bookworm AS builder

WORKDIR /app
COPY . .

RUN cargo build --release --bin jiopad

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system jiopad \
    && useradd --system --gid jiopad --home-dir /data --no-create-home jiopad \
    && mkdir -p /data \
    && chown -R jiopad:jiopad /data

COPY --from=builder /app/target/release/jiopad /usr/local/bin/jiopad

USER jiopad
VOLUME ["/data"]

# Unique rusty-jio testnet ports (+10000 offset from Kaspa; no HTTP /health port):
# 26210 gRPC, 26211 P2P, 28210 wRPC (JSON).
EXPOSE 26210 26211 28210

# Kaspa-style health check via framed wRPC JSON `Ping` (4-byte LE length + `"Ping"`).
HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD ["timeout", "3", "bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/28210 && printf '\\x06\\x00\\x00\\x00\"Ping\"' >&3 && tr -d '\\0' <&3 | grep -q '\"pong\":true'"]

# SECURITY WARNING: The default CMD binds gRPC (26210) and wRPC JSON (28210)
# to 0.0.0.0 so container port forwarding and Compose networks work. On public hosts or RunOnFlux,
# publish these ports strictly as 127.0.0.1:<port>:<port> (or place them behind a TLS + auth
# reverse proxy) — never expose unauthenticated RPC ports directly to the public internet.
ENTRYPOINT ["jiopad"]
CMD ["--testnet", "--utxoindex", "--appdir", "/data", "--grpc-listen", "0.0.0.0:26210", "--p2p-listen", "0.0.0.0:26211", "--rpc-listen", "0.0.0.0:28210"]
