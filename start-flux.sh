#!/usr/bin/env bash
set -euo pipefail

PORT="${PORT:-28110}"
DATA_DIR="${JIOPAD_DATA_DIR:-/data}"
mkdir -p "$DATA_DIR"

echo "Starting jiopad (devnet) on 127.0.0.1:17110..."
jiopad --devnet --utxoindex --appdir "$DATA_DIR" --rpc-listen 127.0.0.1:17110 --p2p-listen 0.0.0.0:17111 &

echo "Starting jio-wallet-web on 0.0.0.0:${PORT}..."
exec jio-wallet-web --listen "0.0.0.0:${PORT}" --rpc 127.0.0.1:17110
