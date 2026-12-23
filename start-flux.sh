#!/usr/bin/env bash
set -euo pipefail

DATA_DIR="${JIOPAD_DATA_DIR:-/data}"
mkdir -p "$DATA_DIR"

echo "Starting jiopad (devnet) with wRPC, P2P, and gRPC..."
exec jiopad --devnet --utxoindex --appdir "$DATA_DIR" \
  --rpc-listen "${JIOPAD_RPC_LISTEN:-0.0.0.0:17110}" \
  --p2p-listen "${JIOPAD_P2P_LISTEN:-0.0.0.0:17111}" \
  --grpc-listen "${JIOPAD_GRPC_LISTEN:-0.0.0.0:17112}" \
  --health-listen "${JIOPAD_HEALTH_LISTEN:-0.0.0.0:16211}"

