#!/usr/bin/env bash
# Build the plugin components into plugins-out/.
# Needs: rustup target wasm32-unknown-unknown, wasm-tools 1.263.0 (cargo install wasm-tools --version =1.263.0 --locked).
# Plugins target wasm32-unknown-unknown (no WASI at all), then `wasm-tools component new` wraps them as components.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
JOBS="${JOBS:-4}"
T=wasm32-unknown-unknown
OUT=plugins-out
mkdir -p "$OUT"
wrap() { wasm-tools component new "target/$T/release/$1.wasm" -o "$OUT/$2"; }

cargo build --release --target "$T" -j "$JOBS" -p plugin-score -p plugin-handler -p plugin-hostile -p plugin-rogue -p plugin-clock
wrap plugin_score score-1.0.0.wasm
wrap plugin_handler handler-1.0.0.wasm
wrap plugin_hostile hostile-1.0.0.wasm
wrap plugin_rogue rogue-1.0.0.wasm
wrap plugin_clock clock-1.0.0.wasm
cargo build --release --target "$T" -j "$JOBS" -p plugin-score --features v2
wrap plugin_score score-2.0.0.wasm
ls -l "$OUT"
