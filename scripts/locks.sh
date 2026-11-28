#!/usr/bin/env bash
# Every Cargo workspace in the repo has its own Cargo.lock: the root one and the spikes' (which path-depend on
# kernel and server crates, so a new dependency there changes their lock too). CI builds each with --locked.
#
#   scripts/locks.sh            # check: every lock is fresh (cargo metadata --locked); exit 1 names the stale ones
#   scripts/locks.sh refresh    # update each lock's workspace entries only (cargo update -w), then check again
set -euo pipefail
cd "$(dirname "$0")/.."

mode=${1:-check}
case "$mode" in check|refresh) ;; *) echo "usage: scripts/locks.sh [check|refresh]" >&2; exit 2 ;; esac

stale=0
while IFS= read -r lock; do
  manifest="$(dirname "$lock")/Cargo.toml"
  [ -f "$manifest" ] || { echo "locks: $lock has no Cargo.toml next to it" >&2; stale=1; continue; }
  if [ "$mode" = refresh ]; then
    cargo update -w --quiet --manifest-path "$manifest"
  fi
  if cargo metadata --locked --format-version 1 --manifest-path "$manifest" >/dev/null 2>&1; then
    echo "locks: $lock fresh" >&2
  else
    echo "locks: $lock is stale: run scripts/locks.sh refresh and commit it" >&2
    stale=1
  fi
done < <(git ls-files '*Cargo.lock')
exit $stale
