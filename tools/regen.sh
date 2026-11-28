#!/usr/bin/env bash
# Regenerate every generated file, or check that none is stale: tools/regen/regen.py, list in tools/regen/generated.toml.
#   tools/regen.sh            # rewrite (after a conflict in a generated file: take main's side, then run this)
#   tools/regen.sh --check    # read-only; exit 1 names each stale file with a diff stat
#
# regen.py needs Python >= 3.11 (tomllib); it also runs the generators' `python3` commands. The first of python3.13,
# python3.12, python3.11 and python3 that is at least 3.11 runs it; else `uv run --no-project --python 3.12 python`;
# else it stops (exit 2) with the fix.
set -euo pipefail

# The probe runs the interpreter itself: a name like python3.11 can point at something else.
PROBE='import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)'
PY=()
for py in python3.13 python3.12 python3.11 python3; do
  if command -v "$py" > /dev/null 2>&1 && "$py" -c "$PROBE" > /dev/null 2>&1; then
    PY=("$py")
    break
  fi
done
if [[ ${#PY[@]} -eq 0 ]] && command -v uv > /dev/null 2>&1 \
  && uv run --no-project --python 3.12 python -c "$PROBE" > /dev/null 2>&1; then
  PY=(uv run --no-project --python 3.12 python)
fi
if [[ ${#PY[@]} -eq 0 ]]; then
  # printf, not cat: the message must print even on a PATH with no coreutils.
  printf '%s\n' \
    "regen.sh: needs Python 3.11 or newer (tomllib); none of python3.13, python3.12, python3.11, python3 is." \
    "Fix: install one of them (any package manager), or install uv" \
    "(https://docs.astral.sh/uv/getting-started/installation/), which regen.sh then uses to run Python 3.12." >&2
  exit 2
fi
here="${BASH_SOURCE[0]%/*}"
[[ "$here" == "${BASH_SOURCE[0]}" ]] && here=.
exec "${PY[@]}" "$here/regen/regen.py" "$@"
