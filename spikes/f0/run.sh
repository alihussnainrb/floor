#!/usr/bin/env bash
# F0 spike: build everything and run each backend through the same benchmark, on Linux.
# Build output goes to $HOME (not the repo's disk). Results land in results/<name>.json.
set -euo pipefail
cd "$(dirname "$0")"

export DATABASE_URL="${DATABASE_URL:-postgres://f0_app:f0_app@127.0.0.1:5432/f0_spike}"
T="${F0_TARGET:-$HOME/f0-target}"
W="${F0_WASM_TARGET:-$HOME/f0-wasm-target}"

CARGO_TARGET_DIR="$T" cargo build --release -p f0-native -p f0-sim
(cd wasm && CARGO_TARGET_DIR="$W" cargo build --release --target wasm32-wasip2)
(cd bun && bun install --frozen-lockfile >/dev/null 2>&1 || bun install >/dev/null)

SIM="$T/release/f0-sim"
COMPONENT="$W/wasm32-wasip2/release/f0_wasm.wasm"
ls -l "$T/release/f0-native" "$COMPONENT" | awk '{print $5, $9}'

only="${1:-all}"
run() { echo "== $1"; "$SIM" reset; "$SIM" bench "$@"; }
[[ $only == all || $only == native ]] && run native -- "$T/release/f0-native"
[[ $only == all || $only == bun ]] && run bun -- bun run bun/index.ts
[[ $only == all || $only == wasm ]] && run wasm "$COMPONENT"
[[ $only == all || $only == wasm-pooling ]] && run wasm-pooling "$COMPONENT" --pooling
# Precompiled at deploy (as floord would), so the host doesn't run Cranelift when it loads it.
if [[ $only == all || $only == wasm-precompiled ]]; then
  "$SIM" precompile "$COMPONENT" "$W/f0_wasm.pooling.cwasm" --pooling
  run wasm-precompiled "$W/f0_wasm.pooling.cwasm" --pooling
fi
echo "results in $(pwd)/results"
