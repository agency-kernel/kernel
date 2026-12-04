#!/usr/bin/env bash
# Build the tests once, run them in shards (tools/ci/README.md "Tests in shards"). The queue's merge run uses it:
#   tools/ci/nextest.sh install              cargo-nextest, the pinned release, checked against its sha256
#   tools/ci/nextest.sh archive <dir>        default-features and --all-features test archives (+ doctests run here)
#   tools/ci/nextest.sh run <dir> <i> <n>    shard i of n of both archives: default without the database, then
#                                            --all-features with it (KERNEL_TEST_DB / KERNEL_REQUIRE_DB set by the job)
# Every test runs in exactly one shard (nextest --partition hash:i/n). Doctests are not in an archive, so `archive`
# runs them once.
set -euo pipefail

NEXTEST_VERSION=0.9.152
NEXTEST_SHA256=d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a
NEXTEST_URL="https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$NEXTEST_VERSION/cargo-nextest-$NEXTEST_VERSION-x86_64-unknown-linux-gnu.tar.gz"

usage() { echo "usage: $0 install | archive <dir> | run <dir> <shard> <shards>" >&2; exit 64; }

install() {
  local bin="${CARGO_HOME:-$HOME/.cargo}/bin" tmp
  if command -v cargo-nextest > /dev/null && cargo-nextest nextest --version | grep -q " $NEXTEST_VERSION "; then
    return 0
  fi
  tmp=$(mktemp -d)
  curl -sSfL --retry 3 -o "$tmp/nextest.tgz" "$NEXTEST_URL"
  echo "$NEXTEST_SHA256  $tmp/nextest.tgz" | sha256sum -c --quiet
  mkdir -p "$bin"
  tar xzf "$tmp/nextest.tgz" -C "$bin" cargo-nextest
  rm -rf "$tmp"
  cargo nextest --version
}

archive() {
  local dir=$1
  mkdir -p "$dir"
  # Default features (the only build without testkit, so production sign-in: lessons tools-speedups-4), then all.
  cargo nextest archive --workspace --archive-file "$dir/default.tar.zst"
  cargo nextest archive --workspace --all-features --archive-file "$dir/all.tar.zst"
  (unset KERNEL_TEST_DB KERNEL_REQUIRE_DB; cargo test --workspace --doc)
  cargo test --workspace --all-features --doc
}

run() {
  local dir=$1 i=$2 n=$3
  [[ "$i" =~ ^[0-9]+$ && "$n" =~ ^[0-9]+$ && "$i" -ge 1 && "$i" -le "$n" ]] || usage
  local rc=0  # both halves always run; the shard fails if either does
  (unset KERNEL_TEST_DB KERNEL_REQUIRE_DB
   cargo-nextest nextest run --archive-file "$dir/default.tar.zst" --workspace-remap . --partition "hash:$i/$n" --no-fail-fast) \
    || rc=1
  cargo-nextest nextest run --archive-file "$dir/all.tar.zst" --workspace-remap . --partition "hash:$i/$n" --no-fail-fast || rc=1
  return "$rc"
}

case "${1:-}" in
  install) [[ $# -eq 1 ]] || usage; install ;;
  archive) [[ $# -eq 2 ]] || usage; archive "$2" ;;
  run) [[ $# -eq 4 ]] || usage; run "$2" "$3" "$4" ;;
  *) usage ;;
esac
