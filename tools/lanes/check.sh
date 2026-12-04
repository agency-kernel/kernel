#!/usr/bin/env bash
# The branch checks a lane runs before handing over (CLAUDE.md "Commands"), the same commands CI runs, each step's
# FULL output in its own log file and one line per step on the terminal: PASS or FAIL, its time and its log. Never a
# filtered tail: a tail once hid real failures, so the verdict is the step's exit code and the evidence is the whole log.
#
#   tools/lanes/check.sh                     # every step, in order; exit 1 if any failed (all steps run anyway)
#   tools/lanes/check.sh fmt clippy          # only these steps
#   tools/lanes/check.sh --logs DIR ...      # logs into DIR (default: .git/check-logs/<UTC time>/)
#   tools/lanes/check.sh --list              # the steps and their commands
#
# Steps (as ci.yml runs them, with RUSTFLAGS="-D warnings" as its env sets): fmt; clippy-default and clippy (without
# and with --all-features); selftests (the tools' self-tests, seconds); regen (tools/regen.sh --check); contract
# (bump.py --check); test-default (default features, no database: what pull request CI runs, the only build without
# testkit); test (--all-features on Postgres: eval "$(tools/cloud-test/setup.sh pg)"); mutate (scripts/mutate.sh
# --check); leak (this branch against kernel main as tools/mainref.py resolves it: origin/main, or KERNEL_MAIN_REF).
# A step that cannot run (no database, no main ref) is a FAIL, never a skip. Tests run --no-fail-fast: every failing
# binary is in the log, not only the first. Runs on bash 3.2 (macOS): no associative arrays, no empty-array expansion.
# A run that stops before its verdict (a bug in this script) exits 70, never 0. Self-test: tools/lanes/selftest.sh.
# disk (tools/lanes/disk.sh) runs before the first step that builds or tests: below its thresholds the run stops
# there with exit 3, printing what to delete and what each frees, and builds nothing.
set -uo pipefail
cd "$(dirname "$0")/../.."
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-D warnings" # ci.yml's env: a warning fails the build here as there

ORDER="disk fmt clippy-default clippy selftests regen contract test-default test mutate leak"
# Steps that build or test: before the first of them, the disk step runs (also when steps are named).
HEAVY="clippy-default clippy selftests regen test-default test"

# The command of step $1; exit status 1 for an unknown step.
cmd_for() {
  case "$1" in
    disk) echo 'tools/lanes/disk.sh' ;;
    fmt) echo 'cargo fmt --all --check' ;;
    clippy-default) echo 'cargo clippy --workspace --all-targets -- -D warnings' ;;
    clippy) echo 'cargo clippy --workspace --all-targets --all-features -- -D warnings' ;;
    selftests) echo 'python3 tools/contract/selftest.py && python3 tools/regen/selftest.py && python3 tools/ci/selftest.py && tools/lanes/selftest.sh && tools/cloud-test/selftest.sh' ;;
    regen) echo 'tools/regen.sh --check' ;;
    contract) echo 'python3 tools/contract/bump.py --check' ;;
    test-default) echo 'env -u KERNEL_TEST_DB -u KERNEL_REQUIRE_DB cargo test --workspace --no-fail-fast' ;;
    test) echo '[ -n "${KERNEL_TEST_DB:-}" ] || { echo "KERNEL_TEST_DB is not set: eval \"\$(tools/cloud-test/setup.sh pg)\""; exit 2; }; cargo test --workspace --all-features --no-fail-fast' ;;
    mutate) echo 'scripts/mutate.sh --check' ;;
    leak) echo 'ref=$(python3 tools/mainref.py) || exit 2; echo "range $ref...HEAD"; python3 tools/leak-check/check.py --range "$ref...HEAD"' ;;
    *) return 1 ;;
  esac
}

# Any exit before a verdict (an error in this script itself) is a failure, never a silent 0.
VERDICT=""
trap '[ -n "$VERDICT" ] || { echo "check.sh: stopped before its verdict: not a pass" >&2; exit 70; }' EXIT

LOGS=""
STEPS=""
while [ $# -gt 0 ]; do
  case "$1" in
    --logs) LOGS="${2:?--logs needs a directory}"; shift ;;
    --list) for s in $ORDER; do printf '%-15s %s\n' "$s" "$(cmd_for "$s")"; done; VERDICT=list; exit 0 ;;
    -h|--help) sed -n '2,20p' "$0"; VERDICT=help; exit 0 ;;
    *) cmd_for "$1" > /dev/null || { echo "check.sh: unknown step '$1' (steps: $ORDER)" >&2; VERDICT=usage; exit 64; }
       STEPS="$STEPS $1" ;;
  esac
  shift
done
[ -n "$STEPS" ] || STEPS="$ORDER"
# Named steps that build or test get the disk step first, once.
case " $STEPS " in
  *" disk "*) ;;
  *) for s in $STEPS; do case " $HEAVY " in *" $s "*) STEPS="disk $STEPS"; break ;; esac; done ;;
esac
LOGS="${LOGS:-$(git rev-parse --git-dir)/check-logs/$(date -u +%Y%m%dT%H%M%SZ)}"
mkdir -p "$LOGS" || exit 1

total=0
nfailed=0
failed=""
for s in $STEPS; do
  total=$((total + 1))
  cmd=$(cmd_for "$s")
  log="$LOGS/$(printf '%02d' "$total")-$s.log"
  start=$(date +%s)
  { echo "\$ $cmd"; echo; } > "$log"
  bash -c "$cmd" >> "$log" 2>&1
  code=$?
  secs=$(($(date +%s) - start))
  { echo; echo "[check.sh] exit $code after ${secs}s"; } >> "$log"
  if [ "$code" -eq 0 ]; then
    printf 'PASS  %-15s %5ss  %s\n' "$s" "$secs" "$log"
  else
    printf 'FAIL  %-15s %5ss  %s  (exit %s)\n' "$s" "$secs" "$log" "$code"
    nfailed=$((nfailed + 1))
    failed="$failed $s"
    if [ "$s" = disk ]; then
      # Too little space: building now would end in a full disk mid-run. Stop before any build, with the list.
      sed -e '1,2d' -e '/^\[check.sh\] exit /d' "$log"
      VERDICT=fail
      echo "check.sh: stopped before building: free space first (exit 3); nothing else ran"
      exit 3
    fi
  fi
done
if [ "$nfailed" -gt 0 ]; then
  VERDICT=fail
  echo "check.sh: $nfailed of $total step(s) failed:$failed; read each whole log above"
  exit 1
fi
VERDICT=pass
echo "check.sh: all $total step(s) passed; logs in $LOGS"
