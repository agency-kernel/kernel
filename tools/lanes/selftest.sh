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
cp "$here/../mainref.py" "$tmp/repo/tools/mainref.py" # the leak step's main ref; the repo has no remote
git -C "$tmp/repo" init -q
cat > "$tmp/bin/cargo" <<'EOF'
#!/bin/sh
echo "fake cargo $*"
echo "a line a tail would have cut"
exit "${FAKE_CARGO_EXIT:-0}"
EOF
chmod +x "$tmp/bin/cargo"
# A copy with a planted bug: an unbound variable before the verdict (what bash 3.2 met at an associative array).
sed 's/^total=0$/total=$PLANTED_UNBOUND/' "$here/check.sh" > "$tmp/repo/tools/lanes/broken.sh"
grep -q PLANTED_UNBOUND "$tmp/repo/tools/lanes/broken.sh" || { echo "selftest: the planted bug did not apply"; exit 1; }

# Where no bash 3.2 is installed (Linux CI), what it lacks is refused by name in every tools/lanes script:
# associative arrays, mapfile/readarray, case conversion, and an array expanded as "${a[@]}" (an unbound-variable
# error under set -u when the array is empty, before bash 4.4; write ${a[@]+"${a[@]}"}). Comment lines and lines
# marked `bash32-scan: ignore` (this scan's own pattern) are skipped.
B4='declare -A|local -A|typeset -A|mapfile|readarray|[$][{][A-Za-z_]+(,,|\^\^)|"[$][{][A-Za-z_]+\[@\][}]"' # bash32-scan: ignore
bash4=$(grep -nE "$B4" "$here"/*.sh | grep -vE '^[^:]+:[0-9]+:[[:space:]]*#' | grep -v 'bash32-scan: ignore' \
  | grep -vE '\[@\]\+"[$][{]' || true)
expect "no bash 4 feature in tools/lanes/*.sh${bash4:+: $bash4}" [ -z "$bash4" ]

shells="bash"
[ -x /bin/bash ] && [ "$(command -v bash)" != /bin/bash ] && shells="$shells /bin/bash"
[ -n "${CHECK_SELFTEST_BASH:-}" ] && shells="$shells $CHECK_SELFTEST_BASH"

for sh in $shells; do
  echo "$sh: $("$sh" -c 'echo "$BASH_VERSION"')"
  run() { # run <out file> <script> <args...>: its exit status is the script's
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

  # A step that cannot run is a FAIL with its own exit code, never a skip or a pass.
  rm -rf "$tmp/logs"
  KERNEL_TEST_DB="" run "$o" check.sh --logs "$tmp/logs" test; code=$?
  expect "test without KERNEL_TEST_DB: run exits 1 (got $code)" [ "$code" -eq 1 ]
  expect "test without KERNEL_TEST_DB: FAIL, step exit 2" grep -qE '^FAIL  test .*[(]exit 2[)]$' "$o"
  expect "test without KERNEL_TEST_DB: the log says why" grep -q 'KERNEL_TEST_DB is not set' "$tmp/logs/01-test.log"
  rm -rf "$tmp/logs"
  KERNEL_MAIN_REF="" KERNEL_MAIN_REMOTE="" run "$o" check.sh --logs "$tmp/logs" leak; code=$?
  expect "leak with no main ref: run exits 1 (got $code)" [ "$code" -eq 1 ]
  expect "leak with no main ref: FAIL, step exit 2" grep -qE '^FAIL  leak .*[(]exit 2[)]$' "$o"
  expect "leak with no main ref: the log names the fix" grep -q 'KERNEL_MAIN_REF' "$tmp/logs/01-leak.log"

  FAKE_CARGO_EXIT=0 run "$o" broken.sh --logs "$tmp/logs" fmt; code=$?
  expect "a bug before the verdict: non-zero (got $code)" [ "$code" -ne 0 ]
  expect "a bug before the verdict: no pass verdict" bash -c "! grep -q 'passed' '$o'"
done

echo
echo "lanes check self-test: $fails failure(s)"
[ "$fails" -eq 0 ]
