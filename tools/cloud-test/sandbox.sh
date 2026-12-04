#!/usr/bin/env bash
# Prebuilt sandbox for cloud lanes: a warm cargo target/ and registry, built nightly from kernel main at the SAME
# checkout path a lane uses, restored at session start, so a fresh lane's first tools/lanes/check.sh compiles only
# what its branch changed. README.md "Prebuilt sandbox" has the measurements.
#
#   tools/cloud-test/sandbox.sh restore         # lane: toolchain, warm target/ + registry, s4-ui node_modules,
#                                                #   Postgres image; any part that cannot be had falls back to cold
#   tools/cloud-test/sandbox.sh build           # nightly: every compile step of check.sh, no test run
#   tools/cloud-test/sandbox.sh pack DIR        # nightly: DIR/<key>.manifest and its parts (each < 2 GiB)
#   tools/cloud-test/sandbox.sh key             # this checkout's key: its absolute path, '/' -> '-'
#   tools/cloud-test/sandbox.sh restore-target  # only the target/ + registry part (tools/cloud-test/selftest.sh)
#
# Keyed per checkout path, never shared across paths (lesson of 29 Nov: a compile cache shared between lane folders
# leaked one folder's absolute paths into another's builds). Build scripts record absolute OUT_DIR paths and binaries
# embed source paths, so a target/ only serves the path it was built at; restore refuses any other.
#
# Freshness: cargo rebuilds a workspace crate when a source file is newer than its build. Restore ages (mtime
# 2000-01-01) every tracked file whose content equals the nightly commit's, and the directories above them; files the
# branch changed, added, deleted or holds modified or untracked keep their time, and so do the directories above them. So
# cargo rebuilds exactly the crates the branch changed (and what depends on them). When the nightly commit is not
# reachable, nothing is aged and only the dependencies are warm.
#
# Overrides: SANDBOX_URL (release download base; a local directory also works), SANDBOX_KEY, CLOUD_PG_* as setup.sh.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$(pwd -P)

SANDBOX_URL="${SANDBOX_URL:-https://github.com/agency-kernel/kernel/releases/download/cloud-sandbox}"
SANDBOX_REPO="${SANDBOX_REPO:-https://github.com/agency-kernel/kernel.git}"
PART_BYTES=$((1900 * 1024 * 1024)) # release assets are capped at 2 GiB each
OLD=946684800                      # 2000-01-01T00:00:00Z: older than any build
CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
# The environment check.sh builds in (ci.yml's env): fingerprints hash RUSTFLAGS, and kernel/build.rs reruns on these.
export RUSTFLAGS="-D warnings"
BUILD_UNSET=(GITHUB_REF PROFILE KERNEL_ALLOW_PLACEHOLDERS CARGO_INCREMENTAL CARGO_TARGET_DIR RUSTC_WRAPPER)

log() { echo "[sandbox] $*" >&2; }
now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN{printf "%.1f", b-a}'; }
key() { echo "${SANDBOX_KEY:-$(echo "$ROOT" | sed -e 's#^/##' -e 's#/#-#g')}"; }
channel() { sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml; }

ensure_zstd() {
  command -v zstd >/dev/null && return 0
  [ "$(id -u)" = 0 ] || { log "zstd missing and not root"; return 1; }
  log "installing zstd"
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq zstd >/dev/null 2>&1 \
    || { apt-get update -qq >/dev/null 2>&1 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq zstd >/dev/null 2>&1; }
}

ensure_toolchain() {
  local ch; ch=$(channel)
  rustup toolchain list 2>/dev/null | grep -q "^$ch-" && return 0
  log "installing Rust $ch"
  rustup toolchain install "$ch" --profile minimal -c rustfmt -c clippy >/dev/null 2>&1
}

# --- nightly side ---------------------------------------------------------------------------------------------------

# Exactly the compile work of check.sh's steps (clippy-default, clippy, test-default, test, and regen's generators),
# in check.sh's environment, without running a test.
build() {
  ensure_toolchain
  local v; for v in "${BUILD_UNSET[@]}"; do unset "$v"; done
  cargo fetch --locked
  cargo clippy --workspace --all-targets -- -D warnings
  cargo clippy --workspace --all-targets --all-features -- -D warnings
  cargo test --workspace --no-run
  cargo test --workspace --all-features --no-run
  tools/regen.sh --check
}

# target/ (without incremental state: rebuilt crates start fresh) and the registry, zstd-compressed, split in parts.
pack() {
  local out=${1:?pack needs an output directory} k sha
  ensure_zstd
  mkdir -p "$out"; k=$(key); sha=$(git rev-parse HEAD)
  rm -f "$out/$k".*
  # Linked executables (test binaries, ~250 MB each) are 3/4 of target/, nearly all debuginfo. Stripping it (times
  # kept: cargo compares mtimes, never contents) cuts the download several-fold; a binary the lane relinks gets its
  # debuginfo back. Libraries (.rlib, proc-macro .so) keep theirs.
  log "stripping debuginfo from linked executables"
  find target/debug -type f -perm -u+x ! -name '*.so' ! -name '*.d' -print0 \
    | xargs -0 -r -P "$(nproc)" -n 8 sh -c 'for f; do head -c 4 "$f" | grep -q ELF && strip -p --strip-debug "$f"; done' sh
  log "packing target/ and the cargo registry for $ROOT"
  tar -C / -I 'zstd -T0 -3' -cf - --exclude='target/debug/incremental' --exclude='target/tmp' \
      "${ROOT#/}/target" "${CARGO_HOME#/}/registry/index" "${CARGO_HOME#/}/registry/cache" "${CARGO_HOME#/}/registry/src" \
    | split -b "$PART_BYTES" -d -a 2 - "$out/$k.tar.zst."
  {
    echo "path $ROOT"
    echo "commit $sha"
    echo "toolchain $(channel)"
    echo "rustflags $RUSTFLAGS"
    (cd "$out" && sha256sum "$k".tar.zst.* | awk '{print "part " $2 " " $1}')
  } > "$out/$k.manifest"
  cat "$out/$k.manifest" >&2
}

# --- lane side ------------------------------------------------------------------------------------------------------

fetch() { # fetch NAME DEST: from SANDBOX_URL (https or a local directory)
  case "$SANDBOX_URL" in
    http*) curl -fsSL --retry 3 -o "$2" "$SANDBOX_URL/$1" ;;
    *) cp "$SANDBOX_URL/$1" "$2" ;;
  esac
}

# Prints the manifest's value for a field.
field() { awk -v f="$1" '$1 == f { $1 = ""; sub(/^ /, ""); print; exit }' "$2"; }

# The nightly commit as a local object, fetching it from the kernel repository when needed; empty when unreachable.
nightly_commit() {
  local sha=$1
  git cat-file -e "$sha^{commit}" 2>/dev/null && { echo "$sha"; return; }
  git fetch -q --depth=1 "$SANDBOX_REPO" "$sha" 2>/dev/null && git cat-file -e "$sha^{commit}" 2>/dev/null && echo "$sha"
}

# Age every tracked file equal to the nightly commit's, and the directories above them; see the header.
age_sources() {
  local sha=$1 changed list
  changed=$(mktemp); list=$(mktemp)
  {
    git diff --name-only --no-renames "$sha" --     # committed and uncommitted changes against the nightly
    git ls-files --others --exclude-standard        # untracked files
  } | sort -u > "$changed"
  git ls-files | sort | comm -23 - "$changed" > "$list"
  # Directories of unchanged files are aged too: build scripts watch directories (packs/, migrations/).
  awk -F/ '{ p = ""; for (i = 1; i < NF; i++) { p = p (i > 1 ? "/" : "") $i; print p } }' "$list" | sort -u >> "$list"
  tr '\n' '\0' < "$list" | xargs -0 -r touch -h -c -d "@$OLD"
  # The directories above a changed, added, deleted or untracked file stay newer than the build.
  while IFS= read -r f; do
    d=$(dirname "$f"); while [ "$d" != . ]; do touch -c "$d"; d=$(dirname "$d"); done
  done < "$changed"
  log "aged $(wc -l < "$list") paths; $(wc -l < "$changed") changed since ${sha:0:12} keep their time"
  rm -f "$changed" "$list"
}

# Extract the parts into a staging directory, only the two trees a pack may hold (target/ of this checkout and the
# cargo registry), then move them into place. The sums come from the same release as the parts, so they prove the
# transfer, not the origin: nothing is written outside the stage until the content is checked. GNU tar strips leading
# '/' and skips '..' members, and creates a symlink with an absolute or '..' target only at the end; a pack never
# holds symlinks, so any symlink refuses the whole pack. On any failure nothing of the pack is left behind.
extract() {
  local man=$1 tmp=$2 stage="$ROOT/.sandbox-stage" rt="${ROOT#/}/target" rr="${CARGO_HOME#/}/registry"
  rm -rf "$stage"; mkdir -p "$stage" || return 1
  if ! cat $(grep '^part ' "$man" | awk -v d="$tmp" '{print d "/" $2}') | tar -C "$stage" --zstd -xf - "$rt" "$rr" 2>"$tmp/tar.err"; then
    log "tar: $(tail -n 2 "$tmp/tar.err" | tr '\n' ' ')"; rm -rf "$stage"; return 1
  fi
  if [ -n "$(find "$stage" -type l -print -quit)" ] || [ ! -d "$stage/$rt/debug" ]; then
    log "pack holds a symlink or no target/debug: refused"; rm -rf "$stage"; return 1
  fi
  rm -rf target && mv "$stage/$rt" target || { rm -rf "$stage" target; return 1; }
  if [ -d "$stage/$rr" ]; then
    mkdir -p "$CARGO_HOME/registry" && cp -a "$stage/$rr/." "$CARGO_HOME/registry/" || { rm -rf "$stage" target; return 1; }
  fi
  rm -rf "$stage"
}

restore_target() {
  local k tmp man want sha t
  k=$(key); tmp=$(mktemp -d); man="$tmp/$k.manifest"
  if [ -d target/debug ]; then log "target/debug exists: keeping it, no restore"; rm -rf "$tmp"; return 0; fi
  fetch "$k.manifest" "$man" 2>/dev/null || { log "no sandbox for key $k at $SANDBOX_URL: cold build"; rm -rf "$tmp"; return 0; }
  want=$(field path "$man")
  [ "$want" = "$ROOT" ] || { log "sandbox $k was built at $want, not $ROOT: refused (keyed per path)"; rm -rf "$tmp"; return 0; }
  [ "$(field toolchain "$man")" = "$(channel)" ] || { log "sandbox toolchain $(field toolchain "$man") != $(channel): cold build"; rm -rf "$tmp"; return 0; }
  ensure_zstd || { log "no zstd: cold build"; rm -rf "$tmp"; return 0; }
  t=$(now)
  # Download every part, check it, then extract once (a broken part leaves nothing half-extracted).
  local name sum ok=1
  while read -r _ name sum; do
    fetch "$name" "$tmp/$name" && echo "$sum  $tmp/$name" | sha256sum -c --quiet - >/dev/null 2>&1 || { ok=0; break; }
  done < <(grep '^part ' "$man")
  [ "$ok" = 1 ] || { log "a part failed to download or verify: cold build"; rm -rf "$tmp"; return 0; }
  log "downloaded $(du -sh "$tmp" | cut -f1) in $(since "$t") s"
  t=$(now)
  extract "$man" "$tmp" || { log "extraction failed: cold build"; rm -rf "$tmp"; return 0; }
  log "extracted in $(since "$t") s"
  sha=$(nightly_commit "$(field commit "$man")") || sha="" # unreachable: no ageing, never an abort
  if [ -n "$sha" ]; then age_sources "$sha"; else log "nightly commit not reachable: only dependencies are warm"; fi
  rm -rf "$tmp"
}

# The Postgres image, pulled ahead so setup.sh pg starts in seconds. dockerd is started for the pull only if needed.
prepull_pg() {
  command -v docker >/dev/null || return 0
  if docker info >/dev/null 2>&1; then tools/cloud-test/setup.sh image || log "Postgres image not pulled"; return 0; fi
  [ "$(id -u)" = 0 ] || return 0
  nohup dockerd >"${TMPDIR:-/tmp}/sandbox-dockerd.log" 2>&1 &
  local pid=$!
  for _ in $(seq 1 60); do docker info >/dev/null 2>&1 && break; sleep 0.5; done
  tools/cloud-test/setup.sh image || log "Postgres image not pulled"
  kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true # no daemon left behind; setup.sh pg starts its own
}

# Never stops a session: each part that fails is reported and the rest still runs; the exit status is always 0.
# SANDBOX_SKIP (words: toolchain ui image) leaves parts out (tools/cloud-test/selftest.sh).
restore() {
  local t; t=$(now)
  skip toolchain || ensure_toolchain || log "toolchain install failed"
  restore_target || log "warm target/ not restored: cold build"
  skip ui || tools/cloud-test/setup.sh ui >/dev/null || log "s4-ui node_modules not installed"
  skip image || prepull_pg || log "Postgres image not pulled"
  log "restore done in $(since "$t") s"
}
skip() { case " ${SANDBOX_SKIP:-} " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

case "${1:-}" in
  restore) restore || true; exit 0 ;;
  build) build ;;
  pack) pack "${2:-}" ;;
  restore-target) restore_target || true; exit 0 ;;
  key) key ;;
  *) sed -n '2,25p' "$0" >&2; exit 64 ;;
esac
