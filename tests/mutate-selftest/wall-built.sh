#!/usr/bin/env bash
# The pretend wall behind a build cache, judged by mtimes as cargo judges its fingerprints: wall.conf is "compiled"
# to $CARGO_TARGET_DIR/wall.bin only when the source is newer than the last build, and the test reads the binary.
# A runner that gives a restored file an mtime older than the last (mutated) build tests a stale binary here.
set -euo pipefail
src="$(dirname "$0")/wall.conf"; bin="${CARGO_TARGET_DIR:?}/wall.bin"
mkdir -p "$CARGO_TARGET_DIR"
# find, not `-nt`: macOS's bash 3.2 compares whole seconds, and a run writes and builds within one.
if [[ ! -e "$bin" || -n "$(find "$src" -newer "$bin")" ]]; then cp "$src" "$bin"; fi
WALL_CONF="$bin" exec "$(dirname "$0")/wall.sh"
