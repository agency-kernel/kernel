#!/usr/bin/env bash
# Self-test of sandbox.sh on a throwaway repository (seconds, no network, no cargo): pack and restore round trip,
# ageing (unchanged files old, changed/untracked files and their directories keep their time), and each refusal that
# must leave a cold build instead of a wrong one: a pack built at another path, a corrupt part, a checksum-valid part
# that does not extract (exit 0 all the same), a member outside the two trees, a symlink, an unreachable nightly commit
# (nothing aged). Run by tools/lanes/check.sh (selftests) and before each nightly sandbox build.
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd -P)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
OLD=946684800
fails=0
expect() { local what=$1; shift; if "$@"; then echo "  ok    $what"; else echo "  FAIL  $what"; fails=$((fails + 1)); fi; }
mtime() { stat -c %Y "$1"; }

R=$T/repo
mkdir -p "$R/tools/cloud-test" "$R/src" "$R/packs/p" "$T/cargo/registry/index" "$T/cargo/registry/cache" "$T/cargo/registry/src"
cp "$HERE/sandbox.sh" "$R/tools/cloud-test/"
cp "$HERE/../../rust-toolchain.toml" "$R/"
echo a > "$R/src/a.rs"; echo b > "$R/src/b.rs"; echo x > "$R/packs/p/x.yaml"; echo i > "$T/cargo/registry/index/i"
git -C "$R" init -q && git -C "$R" add -A && git -C "$R" -c user.name=t -c user.email=t@example.test commit -qm c1
mkdir -p "$R/target/debug" && echo built > "$R/target/debug/out"
export CARGO_HOME=$T/cargo SANDBOX_URL=$T/out SANDBOX_REPO=$T/no-such-repo
S="$R/tools/cloud-test/sandbox.sh"
"$S" pack "$T/out" 2>/dev/null
K=$("$S" key); M=$T/out/$K.manifest
expect "pack writes a manifest with this checkout's real path and one part" \
  grep -qx "path $(cd "$R" && pwd -P)" "$M"
cp "$M" "$T/good.manifest"

restore() { rm -rf "$R/target" "$T/cargo/registry"; "$S" restore-target 2> "$T/log"; }

# Refused: built at another path (keyed per path, lesson of 29 Nov).
sed -i "s#^path .*#path /home/user/elsewhere#" "$M"
restore
expect "a pack built at another path is refused, nothing extracted" \
  bash -c "grep -q 'refused (keyed per path)' '$T/log' && [ ! -e '$R/target' ]"
cp "$T/good.manifest" "$M"

# Refused: a corrupt part.
P=$(ls "$T/out"/*.tar.zst.00); cp "$P" "$T/part.bak"; printf 'x' >> "$P"
restore
expect "a part that fails its checksum gives a cold build, nothing extracted" \
  bash -c "grep -q 'failed to download or verify' '$T/log' && [ ! -e '$R/target' ]"
cp "$T/part.bak" "$P"

# A hand-made pack: the files of $T/craft (paths relative to /), checksum-valid, as a swapped release asset would be.
craft() {
  local part=$T/out/$K.tar.zst.00
  if [ "${1:-}" = notzstd ]; then echo "not a zstd stream" > "$part"; else (cd "$T/craft" && tar --zstd -cf "$part" *); fi
  sed -i '/^part /d' "$M"; echo "part $K.tar.zst.00 $(sha256sum "$part" | cut -d' ' -f1)" >> "$M"
}
RT="$(cd "$R" && pwd -P)"; RT="${RT#/}/target"
cp "$P" "$T/good.part"

# Never stops a session: a checksum-valid part that is not a zstd stream (truncated upload, full disk).
craft notzstd
restore; code=$?
expect "a broken part exits 0 with no target/ (restore-target)" bash -c "[ $code = 0 ] && [ ! -e '$R/target' ]"
rm -rf "$R/target"; SANDBOX_SKIP="toolchain ui image" "$S" restore 2> "$T/log"; code=$?
expect "... and restore itself exits 0 and says the build is cold" \
  bash -c "[ $code = 0 ] && grep -q 'cold build' '$T/log' && [ ! -e '$R/target' ]"

# A pack may only write this checkout's target/ and the registry; a symlink refuses the whole pack.
rm -rf "$T/craft"; mkdir -p "$T/craft/$RT/debug" "$T/craft/${T#/}" "$T/craft/${CARGO_HOME#/}/registry/index"
echo i > "$T/craft/${CARGO_HOME#/}/registry/index/i"
echo built > "$T/craft/$RT/debug/out"; echo evil > "$T/craft/${T#/}/outside"
craft
restore
expect "a member outside target/ and the registry is not written" \
  bash -c "[ ! -e '$T/outside' ] && [ \"\$(cat '$R/target/debug/out')\" = built ] && [ ! -e '$R/.sandbox-stage' ]"
ln -s /etc "$T/craft/$RT/debug/link"
craft
restore
expect "a pack holding a symlink is refused, nothing extracted" \
  bash -c "grep -q 'symlink' '$T/log' && [ ! -e '$R/target' ] && [ ! -e '$R/.sandbox-stage' ]"
cp "$T/good.part" "$P"; cp "$T/good.manifest" "$M"

# Round trip with a branch: b.rs changed, packs/p/new.yaml untracked.
echo b2 > "$R/src/b.rs"; echo n > "$R/packs/p/new.yaml"
restore
expect "restore extracts target/ and the registry" \
  bash -c "[ \"\$(cat '$R/target/debug/out')\" = built ] && [ -f '$T/cargo/registry/index/i' ]"
expect "an unchanged tracked file is aged" [ "$(mtime "$R/src/a.rs")" = "$OLD" ]
expect "a changed file keeps its time" [ "$(mtime "$R/src/b.rs")" -gt "$OLD" ]
expect "the directory of a changed file keeps its time" [ "$(mtime "$R/src")" -gt "$OLD" ]
expect "the directory of an untracked file keeps its time (build scripts watch directories)" \
  [ "$(mtime "$R/packs/p")" -gt "$OLD" ]
expect "an existing target/debug is kept, no restore" \
  bash -c "'$S' restore-target 2>&1 | grep -q 'target/debug exists'"

# Unreachable nightly commit: nothing aged (a wrong age would make cargo reuse a stale build).
sed -i "s#^commit .*#commit $(printf '0%.0s' $(seq 40))#" "$M"
touch "$R/src/a.rs"
restore
expect "an unreachable nightly commit ages nothing" \
  bash -c "grep -q 'not reachable' '$T/log' && [ \$(stat -c %Y '$R/src/a.rs') -gt $OLD ]"

[ "$fails" -eq 0 ] || { echo "  last restore log:"; sed "s#^#    #" "$T/log"; }
echo "sandbox self-test: $fails failure(s)"
[ "$fails" -eq 0 ]
