#!/usr/bin/env bash
set -euo pipefail
cargo fuzz run "${1:-quhash}"
