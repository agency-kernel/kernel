#!/usr/bin/env bash
# Approves a branch for the merge queue: tags the branch's current head ON THE REMOTE (not your local copy) as
# <tag_prefix><branch>/<short-sha> and pushes the tag, which starts .github/workflows/merge-queue.yml.
# Usage: tools/merge-queue/approve.sh <branch>     (run inside a clone whose `origin` is the repository)
#        tools/merge-queue/approve.sh --which-python   (prints the Python it would use, then exits)
# Approve only the commit that was reviewed: a push after this needs a new approval (the queue refuses a stale one).
#
# queue.py runs on python3 3.9 or newer (macOS ships 3.9): it reads config.toml with tomllib, tomli or its own small
# reader. With no such python3 it stops with the fix. Nothing falls back to the merge button (AGENTS.md "Flow").
set -euo pipefail

# The probe runs the interpreter itself: the name alone says nothing about its version.
PROBE='import sys; sys.exit(0 if sys.version_info >= (3, 9) else 1)'

pick_python() {
  if command -v python3 > /dev/null 2>&1 && python3 -c "$PROBE" > /dev/null 2>&1; then
    PY=(python3)
    return 0
  fi
  local found="none"
  if command -v python3 > /dev/null 2>&1; then
    found="python3 $(python3 -c 'import platform; print(platform.python_version())' 2>/dev/null || echo '?')"
  fi
  # printf, not cat: the message must print even on a PATH with no coreutils.
  printf '%s\n' \
    "approve.sh: the merge queue needs python3 3.9 or newer; found: $found." \
    "Fix: install Python 3.9+ (any package manager) so that python3 runs it." \
    "Do not use the merge button instead: changes land through the queue only (AGENTS.md \"Flow\")." >&2
  return 69
}

[[ $# -eq 1 ]] || { echo "usage: $0 <branch> | --which-python" >&2; exit 64; }
PY=()
pick_python || exit $?
if [[ "$1" == --which-python ]]; then
  echo "${PY[*]}"
  exit 0
fi
here="${BASH_SOURCE[0]%/*}"
[[ "$here" == "${BASH_SOURCE[0]}" ]] && here=.
exec "${PY[@]}" "$here/queue.py" approve "$1"
