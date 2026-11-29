#!/usr/bin/env bash
# Self-test of tools/lanes/check.sh, in a temporary tree with a fake `cargo` (seconds, no build): --list names every
# step; a failing step prints FAIL, keeps its whole output in its log and makes the run exit 1; a passing one prints
# PASS and exits 0; an unknown step exits 64; a planted bug before the verdict exits non-zero, never 0.
# Runs each case under every bash it finds (`bash` on PATH and /bin/bash): on macOS /bin/bash is 3.2, the version
# a script with bash 4 features fails on silently. CHECK_SELFTEST_BASH adds one more interpreter.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fails=0

expect() { # expect <description> <condition...>
  local what="$1"; shift
  if "$@"; then echo "  ok    $what"; else echo "  FAIL  $what"; fails=$((fails + 1)); fi
}

mkdir -p "$tmp/repo/tools/lanes" "$tmp/bin"
cp "$here/check.sh" "$tmp/repo/tools/lanes/check.sh"
git -C "$tmp/repo" init -q
cat > "$tmp/bin/cargo" <<'EOF'
#!/bin/sh
echo "fake cargo $*"
echo "a line a tail would have cut"
exit "${FAKE_CARGO_EXIT:-0}"
EOF
chmod +x "$tmp/bin/cargo"
# A copy with a planted bug: an unbound variable before the verdict (what bash 3.2 met at `declare -A`).
sed 's/^total=0$/total=$PLANTED_UNBOUND/' "$here/check.sh" > "$tmp/repo/tools/lanes/broken.sh"
grep -q PLANTED_UNBOUND "$tmp/repo/tools/lanes/broken.sh" || { echo "selftest: the planted bug did not apply"; exit 1; }

# Where no bash 3.2 is installed (Linux CI), the bash 4 features it lacks are refused by name.
expect "check.sh uses no bash 4 feature (declare -A, mapfile, readarray, case conversion)" \
  bash -c "! grep -nE 'declare -A|local -A|typeset -A|mapfile|readarray|\\\$\\{[A-Za-z_]+(,,|\\^\\^)' '$here/check.sh'"

shells="bash"
[ -x /bin/bash ] && [ "$(command -v bash)" != /bin/bash ] && shells="$shells /bin/bash"
[ -n "${CHECK_SELFTEST_BASH:-}" ] && shells="$shells $CHECK_SELFTEST_BASH"

for sh in $shells; do
  echo "$sh: $("$sh" -c 'echo "$BASH_VERSION"')"
  run() { # run <exit var> <out file> <script> <args...>
    local out="$1" script="$2"; shift 2
    PATH="$tmp/bin:$PATH" "$sh" "$tmp/repo/tools/lanes/$script" "$@" > "$out" 2>&1
  }
  o="$tmp/out"
  run "$o" check.sh --list; code=$?
  expect "--list exits 0" [ "$code" -eq 0 ]
  expect "--list names all 10 steps" [ "$(grep -cE '^(fmt|clippy-default|clippy|selftests|regen|contract|test-default|test|mutate|leak) ' "$o")" -eq 10 ]

  rm -rf "$tmp/logs"
  FAKE_CARGO_EXIT=3 run "$o" check.sh --logs "$tmp/logs" fmt; code=$?
  expect "a failing step: exit 1 (got $code)" [ "$code" -eq 1 ]
  expect "a failing step: one FAIL line" grep -q '^FAIL  fmt ' "$o"
  expect "a failing step: no pass verdict" bash -c "! grep -q 'passed' '$o'"
  expect "a failing step: the whole output is in its log" grep -q 'a line a tail would have cut' "$tmp/logs/01-fmt.log"
  expect "a failing step: its log ends with the exit code" grep -q 'exit 3 after' "$tmp/logs/01-fmt.log"

  rm -rf "$tmp/logs"
  FAKE_CARGO_EXIT=3 run "$o" check.sh --logs "$tmp/logs" fmt clippy-default; code=$?
  expect "every step runs after a failure (2 logs)" [ "$(ls "$tmp/logs" | wc -l | tr -d ' ')" -eq 2 ]

  rm -rf "$tmp/logs"
  FAKE_CARGO_EXIT=0 run "$o" check.sh --logs "$tmp/logs" fmt; code=$?
  expect "a passing step: exit 0 (got $code)" [ "$code" -eq 0 ]
  expect "a passing step: one PASS line" grep -q '^PASS  fmt ' "$o"

  run "$o" check.sh nosuchstep; code=$?
  expect "an unknown step: exit 64 (got $code)" [ "$code" -eq 64 ]

  FAKE_CARGO_EXIT=0 run "$o" broken.sh --logs "$tmp/logs" fmt; code=$?
  expect "a bug before the verdict: non-zero (got $code)" [ "$code" -ne 0 ]
  expect "a bug before the verdict: no pass verdict" bash -c "! grep -q 'passed' '$o'"
done

echo
echo "lanes check self-test: $fails failure(s)"
[ "$fails" -eq 0 ]
