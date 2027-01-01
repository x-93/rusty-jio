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

# Kaspa-style testnet ports for RunOnFlux / Docker Compose:
# 15210 gRPC (protowire.RPC/MessageStream), 15211 P2P, 17210 wRPC (Borsh), 18210 wRPC (JSON), 15212 HTTP /health.
EXPOSE 15210 15211 17210 18210 15212

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD ["timeout", "3", "bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/15212 && printf 'GET /health HTTP/1.1\\r\\nHost: localhost\\r\\nConnection: close\\r\\n\\r\\n' >&3 && grep -q '200 OK' <&3"]

# SECURITY WARNING: The default CMD binds gRPC (15210) and wRPC (17210/18210)
# to 0.0.0.0 so container port forwarding and Compose networks work. On public hosts or RunOnFlux,
# publish these ports strictly as 127.0.0.1:<port>:<port> (or place them behind a TLS + auth
# reverse proxy) — never expose unauthenticated RPC ports directly to the public internet.
ENTRYPOINT ["jiopad"]
CMD ["--testnet", "--utxoindex", "--appdir", "/data", "--rpclisten", "0.0.0.0:15210", "--listen", "0.0.0.0:15211", "--rpclisten-borsh", "0.0.0.0:17210", "--rpclisten-json", "0.0.0.0:18210", "--health-listen", "0.0.0.0:15212"]
