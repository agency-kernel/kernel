#!/usr/bin/env bash
# Self-hosted runner speed-ups (docs/runner.md, "Speed"). A CI step runs this before the first cargo step and it
# writes variables to $GITHUB_ENV for the steps after it. Each tool is used only when its binary is on PATH and it
# passes a probe; anything missing or failing leaves the build exactly as before (plain rustc, the default linker).
# On a GitHub-hosted runner it writes nothing, even if the workflow step's `if:` were dropped.
#
#   sccache  report only: the runner image sets RUSTC_WRAPPER=sccache and SCCACHE_DIR in its ENV; this never sets
#            or overrides either, it only says whether the image's sccache is on PATH and in use
#   mold     appends -C link-arg=-fuse-ld=mold to RUSTFLAGS, on x86_64 Linux only, when `cc` links with it
#
# Self-test: tools/ci/selftest.py ("runner speed").
set -u

out=${GITHUB_ENV:?GITHUB_ENV is not set}

if [ "${RUNNER_ENVIRONMENT:-}" != self-hosted ]; then
  echo "runner speed: not a self-hosted runner (${RUNNER_ENVIRONMENT:-unknown}), nothing changed"
  exit 0
fi

if [ "${RUSTC_WRAPPER:-}" = sccache ] && command -v sccache >/dev/null 2>&1; then
  echo "runner speed: sccache in use (image settings, SCCACHE_DIR=${SCCACHE_DIR:-unset})"
elif [ "${RUSTC_WRAPPER:-}" = sccache ]; then
  echo "runner speed: RUSTC_WRAPPER=sccache but no sccache on PATH; the image is broken, cargo will fail"
elif command -v sccache >/dev/null 2>&1; then
  echo "runner speed: sccache on PATH but RUSTC_WRAPPER is '${RUSTC_WRAPPER:-}', not used (left as set)"
else
  echo "runner speed: no sccache, plain rustc"
fi

if ! command -v mold >/dev/null 2>&1; then
  echo "runner speed: no mold on PATH, default linker"
elif [ "$(uname -s)-$(uname -m)" != Linux-x86_64 ]; then
  echo "runner speed: not x86_64 Linux ($(uname -s)-$(uname -m)), default linker"
else
  probe=$(mktemp -d)
  printf 'int main(void){return 0;}\n' > "$probe/p.c"
  if cc -fuse-ld=mold -o "$probe/p" "$probe/p.c" >/dev/null 2>&1; then
    echo "RUSTFLAGS=${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-fuse-ld=mold" >> "$out"
    echo "runner speed: mold on (RUSTFLAGS=${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-fuse-ld=mold)"
  else
    echo "runner speed: cc cannot link with -fuse-ld=mold, default linker"
  fi
  rm -rf "$probe"
fi
exit 0
