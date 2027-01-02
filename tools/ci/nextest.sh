#!/usr/bin/env bash
# Build the tests once, run them in shards (tools/ci/README.md "Tests in shards"). The queue's merge run uses it:
#   tools/ci/nextest.sh install              cargo-nextest, the pinned release, checked against its sha256
#   tools/ci/nextest.sh archive <dir>        default-features and --all-features test archives (+ doctests run here)
#   tools/ci/nextest.sh run <dir> <i> <n>    shard i of n of both archives: default without the database, then
#                                            --all-features with it (KERNEL_TEST_DB / KERNEL_REQUIRE_DB set by the job);
#                                            tests dealt by measured time (shard_plan.py, test-times.txt)
#   tools/ci/nextest.sh smoke <dir>          the server::startup tests from the --all-features archive in shard mode
#                                            (no target/ of this job), right after `archive`
# Every test runs in exactly one shard: each shard lists both archives and computes the same plan (tools/ci/shard_plan.py
# from tools/ci/test-times.txt, slowest first on the least loaded shard), then runs only its own tests. Until 1 Jan it
# was `--partition hash:i/n`, which deals by name: shard 10 of 14 then hit the limit in every attempt of a merge run.
# Both live in the tested tree, so a change to either acts on the merge run that tests it (ci.yml comes from main).
# Doctests are not in an archive, so `archive` runs them once.
set -euo pipefail

NEXTEST_VERSION=0.9.152
NEXTEST_SHA256=d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a
NEXTEST_URL="https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$NEXTEST_VERSION/cargo-nextest-$NEXTEST_VERSION-x86_64-unknown-linux-gnu.tar.gz"

usage() { echo "usage: $0 install | archive <dir> [default|all] | run <dir> <shard> <shards> | smoke <dir>" >&2; exit 64; }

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

# One build, or both: the merge run builds each in its own job, side by side (ci.yml `test` and `test-archive-all`,
# kgap-archive-split-1). Each build runs its own doctests, which an archive cannot hold.
archive() {
  local dir=$1 which=${2:-both}
  mkdir -p "$dir"
  # Default features: the only build without testkit, so production sign-in (lessons tools-speedups-4).
  if [ "$which" != all ]; then
    cargo nextest archive --workspace --archive-file "$dir/default.tar.zst"
    (unset KERNEL_TEST_DB KERNEL_REQUIRE_DB; cargo test --workspace --doc)
  fi
  if [ "$which" != default ]; then
    cargo nextest archive --workspace --all-features --archive-file "$dir/all.tar.zst"
    cargo test --workspace --all-features --doc
  fi
}

# One archive's tests, from the checkout root. The archive is extracted INTO the checkout (target/ lands where the
# build job had it, $GITHUB_WORKSPACE/target on every hosted job), not into a temporary directory: tests that start a
# binary use env!("CARGO_BIN_EXE_server"), a path fixed at compile time, and in a temporary extraction it does not
# exist, so every server::startup and server::roles test failed in each shard (4 Dec, main 202229a). Each archive
# overwrites the previous one's binaries just before its own tests run.
nx() {
  local archive=$1; shift
  cargo-nextest nextest run --archive-file "$archive" --workspace-remap . --extract-to . --extract-overwrite "$@"
}

# The tests of one archive, as JSON (listing runs each test binary with --list, so it extracts the archive too).
nl() {
  cargo-nextest nextest list --archive-file "$1" --workspace-remap . --extract-to . --extract-overwrite \
    --message-format json
}
run() {
  local dir=$1 i=$2 n=$3
  [[ "$i" =~ ^[0-9]+$ && "$n" =~ ^[0-9]+$ && "$i" -ge 1 && "$i" -le "$n" ]] || usage
  local here lists filters default all
  here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  lists="$(mktemp -d)"
  (unset KERNEL_TEST_DB KERNEL_REQUIRE_DB; nl "$dir/default.tar.zst") > "$lists/default.json"
  nl "$dir/all.tar.zst" > "$lists/all.json"
  local times="${TEST_TIMES:-$here/test-times.txt}"  # TEST_TIMES: the self-test's own
  filters="$(python3 "$here/shard_plan.py" filter --times "$times" --shard "$i" --of "$n" \
    --list "default=$lists/default.json" --list "all=$lists/all.json")"
  python3 "$here/shard_plan.py" show --times "$times" --of "$n" \
    --list "default=$lists/default.json" --list "all=$lists/all.json" | sed "s/^shard $(printf '%2d' "$i"):/& (this one)/"
  default="$(printf '%s\n' "$filters" | sed -n 's/^default\t//p')"
  all="$(printf '%s\n' "$filters" | sed -n 's/^all\t//p')"
  local rc=0  # both halves always run; the shard fails if either does
  if [ -n "$default" ]; then
    (unset KERNEL_TEST_DB KERNEL_REQUIRE_DB
     nx "$dir/default.tar.zst" -E "$default" --no-fail-fast) \
      || rc=1
  fi
  if [ -n "$all" ]; then
    nx "$dir/all.tar.zst" -E "$all" --no-fail-fast || rc=1
  fi
  return "$rc"
}

# Shard mode on the build job, before the archives are uploaded: with this job's target/ moved aside (a shard's
# checkout has none), the server tests that start the binary run from the --all-features archive exactly as a shard
# runs them. Fails here, once, instead of in every shard; target/ is put back either way.
smoke() {
  local dir=$1 aside rc=0
  aside="$(mktemp -d)/target"
  if [ -d target ]; then mv target "$aside"; fi
  nx "$dir/all.tar.zst" -E 'binary(startup)' --no-fail-fast || rc=1
  rm -rf target
  if [ -d "$aside" ]; then mv "$aside" target; fi
  return "$rc"
}

case "${1:-}" in
  install) [[ $# -eq 1 ]] || usage; install ;;
  archive) [[ $# -eq 2 || ( $# -eq 3 && "$3" =~ ^(default|all)$ ) ]] || usage; archive "$2" "${3:-both}" ;;
  run) [[ $# -eq 4 ]] || usage; run "$2" "$3" "$4" ;;
  smoke) [[ $# -eq 2 ]] || usage; smoke "$2" ;;
  *) usage ;;
esac
