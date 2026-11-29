#!/usr/bin/env bash
# Self-test of tools/lanes/check.sh, in a temporary tree with a fake `cargo` (seconds, no build): --list names every
# step; a failing step prints FAIL, keeps its whole output in its log and makes the run exit 1; a passing one prints
# PASS and exits 0; an unknown step exits 64; a planted bug before the verdict exits non-zero, never 0. The disk
# step (tools/lanes/disk.sh, with a fake `df` and `docker`): low free space on disk or on the Postgres tmpfs stops
# the run with exit 3 before any build, naming each thing to delete with its size. And scripts/mutate.sh, on a
# fixture repository (no cargo), removes its scratch builds when it ends, also when it is terminated.
# Runs each case under every bash it finds (`bash` on PATH and /bin/bash): on macOS /bin/bash is 3.2, the version
# a script with bash 4 features fails on silently. CHECK_SELFTEST_BASH adds one more interpreter.
set -uo pipefail
# Hermetic: the caller's target dir, scratch, thresholds and container must not change a result (scripts/mutate.sh
# exports CARGO_TARGET_DIR to the very commands it runs, this self-test among them). Each case sets its own.
unset CARGO_TARGET_DIR MUTATE_SCRATCH MUTATE_TARGET_DIR MUTATE_LIST LANE_MIN_FREE_GB LANE_MIN_PG_FREE_GB CLOUD_PG_NAME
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
cp "$here/disk.sh" "$tmp/repo/tools/lanes/disk.sh"
cp "$here/../mainref.py" "$tmp/repo/tools/mainref.py" # the leak step's main ref; the repo has no remote
git -C "$tmp/repo" init -q
cat > "$tmp/bin/cargo" <<'EOF'
#!/bin/sh
echo "fake cargo $*"
: > "${FAKE_CARGO_MARK:-/dev/null}"
echo "a line a tail would have cut"
exit "${FAKE_CARGO_EXIT:-0}"
EOF
chmod +x "$tmp/bin/cargo"
# df -Pk <path>: one filesystem with FAKE_DF_AVAIL_KB free (default 100 GiB).
cat > "$tmp/bin/df" <<'FAKE'
#!/bin/sh
echo "Filesystem 1024-blocks Used Available Capacity Mounted on"
echo "fakefs 209715200 0 ${FAKE_DF_AVAIL_KB:-104857600} 1% /fake"
FAKE
# The Postgres container: none, unless FAKE_PG=tmpfs (running, data dir on tmpfs, FAKE_PG_AVAIL_KB free).
cat > "$tmp/bin/docker" <<'FAKE'
#!/bin/sh
[ "${FAKE_PG:-}" = tmpfs ] || exit 1
case "$1 $2 $*" in
  "container inspect"*State*) echo running ;;
  "container inspect"*Tmpfs*) echo "/var/lib/postgresql/data " ;;
  exec*) echo "Filesystem 1K-blocks Used Available Use% Mounted on"
         echo "tmpfs 8257536 ${FAKE_PG_USED_KB:-8000000} ${FAKE_PG_AVAIL_KB:-257536} 97% /var/lib/postgresql/data" ;;
  *) exit 1 ;;
esac
FAKE
chmod +x "$tmp/bin/df" "$tmp/bin/docker"
# What the disk step lists: an incremental cache, a spike's target and a killed run's mutation scratch, 2 MiB each.
for d in "$tmp/repo/target/debug/incremental" "$tmp/repo/spikes/s9/target" "$tmp/tmpdir/mutate-scratch.left"; do
  mkdir -p "$d" && dd if=/dev/zero of="$d/blob" bs=1024 count=2048 2> /dev/null
done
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
    TMPDIR="$tmp/tmpdir" PATH="$tmp/bin:$PATH" "$sh" "$tmp/repo/tools/lanes/$script" "$@" > "$out" 2>&1
  }
  o="$tmp/out"
  run "$o" check.sh --list; code=$?
  expect "--list exits 0" [ "$code" -eq 0 ]
  expect "--list names all 11 steps" [ "$(grep -cE '^(disk|fmt|clippy-default|clippy|selftests|regen|contract|test-default|test|mutate|leak) ' "$o")" -eq 11 ]

  rm -rf "$tmp/logs"
  FAKE_CARGO_EXIT=3 run "$o" check.sh --logs "$tmp/logs" fmt; code=$?
  expect "a failing step: exit 1 (got $code)" [ "$code" -eq 1 ]
  expect "a failing step: one FAIL line" grep -q '^FAIL  fmt ' "$o"
  expect "a failing step: no pass verdict" bash -c "! grep -q 'passed' '$o'"
  expect "a failing step: the whole output is in its log" grep -q 'a line a tail would have cut' "$tmp/logs/01-fmt.log"
  expect "a failing step: its log ends with the exit code" grep -q 'exit 3 after' "$tmp/logs/01-fmt.log"

  rm -rf "$tmp/logs"
  FAKE_CARGO_EXIT=3 run "$o" check.sh --logs "$tmp/logs" fmt clippy-default; code=$?
  expect "every step runs after a failure (disk first, then 2 steps: 3 logs)" [ "$(ls "$tmp/logs" | wc -l | tr -d ' ')" -eq 3 ]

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
  expect "test without KERNEL_TEST_DB: the log says why" grep -q 'KERNEL_TEST_DB is not set' "$tmp/logs/02-test.log"
  rm -rf "$tmp/logs"
  KERNEL_MAIN_REF="" KERNEL_MAIN_REMOTE="" run "$o" check.sh --logs "$tmp/logs" leak; code=$?
  expect "leak with no main ref: run exits 1 (got $code)" [ "$code" -eq 1 ]
  expect "leak with no main ref: FAIL, step exit 2" grep -qE '^FAIL  leak .*[(]exit 2[)]$' "$o"
  expect "leak with no main ref: the log names the fix" grep -q 'KERNEL_MAIN_REF' "$tmp/logs/01-leak.log"

  # Disk: too little free space stops the run before any build, with its own exit code and the list.
  rm -rf "$tmp/logs" "$tmp/cargo-ran"
  FAKE_DF_AVAIL_KB=1048576 FAKE_CARGO_MARK="$tmp/cargo-ran" run "$o" check.sh --logs "$tmp/logs" fmt clippy; code=$?
  expect "low disk: exit 3 (got $code)" [ "$code" -eq 3 ]
  expect "low disk: FAIL disk" grep -q '^FAIL  disk ' "$o"
  expect "low disk: nothing built (no cargo run, one log)" \
    [ ! -e "$tmp/cargo-ran" -a "$(ls "$tmp/logs" | wc -l | tr -d ' ')" -eq 1 ]
  expect "low disk: says which filesystem and the threshold" grep -q '1.0G free, below 10G (LANE_MIN_FREE_GB): LOW' "$o"
  expect "low disk: names the incremental cache with its size" grep -qE ' 2M +rm -rf target/debug/incremental ' "$o"
  expect "low disk: names a spike's target with its size" grep -qE ' 2M +rm -rf spikes/s9/target ' "$o"
  expect "low disk: names a killed run's mutation scratch" grep -qE ' 2M +rm -rf .*/mutate-scratch.left ' "$o"
  expect "low disk: names cargo clean" grep -qE ' cargo clean ' "$o"
  expect "low disk: no pass verdict" bash -c "! grep -q 'passed' '$o'"
  rm -rf "$tmp/logs"
  FAKE_DF_AVAIL_KB=1048576 LANE_MIN_FREE_GB=1 run "$o" check.sh --logs "$tmp/logs" clippy; code=$?
  expect "a lower LANE_MIN_FREE_GB lets the run go on (got $code)" [ "$code" -eq 0 ]
  rm -rf "$tmp/logs" "$tmp/cargo-ran"
  FAKE_PG=tmpfs FAKE_PG_AVAIL_KB=257536 FAKE_CARGO_MARK="$tmp/cargo-ran" run "$o" check.sh --logs "$tmp/logs" test; code=$?
  expect "a full Postgres tmpfs: exit 3 (got $code)" [ "$code" -eq 3 ]
  expect "a full Postgres tmpfs: says so" grep -q 'tmpfs /var/lib/postgresql/data has 252M free, below 2G' "$o"
  expect "a full Postgres tmpfs: names the reset and what it frees" grep -qE '7.6G +tools/cloud-test/setup.sh reset ' "$o"
  expect "a full Postgres tmpfs: nothing ran" [ ! -e "$tmp/cargo-ran" ]
  rm -rf "$tmp/logs" "$tmp/cargo-ran"
  FAKE_PG=tmpfs FAKE_PG_AVAIL_KB=4194304 FAKE_CARGO_MARK="$tmp/cargo-ran" run "$o" check.sh --logs "$tmp/logs" clippy; code=$?
  expect "room on both: exit 0, then the build runs (got $code)" [ "$code" -eq 0 -a -e "$tmp/cargo-ran" ]
  expect "room on both: disk PASS" grep -q '^PASS  disk ' "$o"
  rm -rf "$tmp/logs"
  FAKE_DF_AVAIL_KB=1048576 run "$o" check.sh --logs "$tmp/logs" fmt; code=$?
  expect "a step that builds nothing gets no disk step (fmt alone passes on a low disk)" \
    [ "$code" -eq 0 -a -e "$tmp/logs/01-fmt.log" ]

  FAKE_CARGO_EXIT=0 run "$o" broken.sh --logs "$tmp/logs" fmt; code=$?
  expect "a bug before the verdict: non-zero (got $code)" [ "$code" -ne 0 ]
  expect "a bug before the verdict: no pass verdict" bash -c "! grep -q 'passed' '$o'"
done

# scripts/mutate.sh removes its scratch builds when it ends, on a fixture repository: two files, an entry on each
# (no cargo). Needs python3 with PyYAML (the registry reader), as scripts/mutate.sh does.
echo "scripts/mutate.sh scratch clean-up"
fx="$tmp/fx"
mkdir -p "$fx/scripts" "$fx/fx" "$fx/tools/mutations" "$tmp/mtmp"
cp "$here/../../scripts/mutate.sh" "$fx/scripts/"
cp "$here/../mutations/registry.py" "$fx/tools/mutations/"
for f in a b; do printf 'guard=on\n' > "$fx/fx/$f.conf"; done
{ echo "format: mutations/1"; echo "mutations:"
  for f in a b; do
    echo "  - { id: $f, rule: T9, file: fx/$f.conf, search: \"guard=on\", replace: \"guard=off\", run: \"sleep \${FX_SLEEP:-0}; grep -q '^guard=on\$' fx/$f.conf || { echo breached; exit 1; }\", fails_with: breached }"
  done; } > "$fx/m.yaml"
git -C "$fx" init -q
fxm() { MUTATE_LIST="$fx/m.yaml" TMPDIR="$tmp/mtmp" "$fx/scripts/mutate.sh" "$@"; }
out=$(fxm --jobs 1 2>&1); code=$?
scratch=$(printf '%s\n' "$out" | sed -n 's/^\[mutate\] scratch copy: //p')
expect "mutate: the fixture run catches both (exit $code)" [ "$code" -eq 0 ]
case "$scratch" in "$tmp/mtmp"/mutate-scratch.*) named=yes ;; *) named=no ;; esac
expect "mutate: a temporary scratch is named mutate-scratch.* ($scratch)" [ "$named" = yes ]
expect "mutate: a temporary scratch is removed at the end" [ -n "$scratch" -a ! -e "$scratch" ]
for j in 1 2; do
  rm -rf "$tmp/given"
  MUTATE_SCRATCH="$tmp/given" fxm --jobs "$j" > /dev/null 2>&1
  left=$(cd "$tmp/given" && ls -d repo target j*/repo j*/target 2> /dev/null | tr '\n' ' ')
  expect "mutate --jobs $j: a given MUTATE_SCRATCH loses its builds (left: ${left:-none})" [ -z "$left" ]
  expect "mutate --jobs $j: a given MUTATE_SCRATCH keeps its results" [ -n "$(ls "$tmp/given/res" 2> /dev/null)" ]
done
rm -rf "$tmp/given" "$tmp/gtarget"
MUTATE_SCRATCH="$tmp/given" MUTATE_TARGET_DIR="$tmp/gtarget" fxm --jobs 1 > /dev/null 2>&1
expect "mutate: with MUTATE_TARGET_DIR too (warm builds on purpose) the repo copy stays" [ -d "$tmp/given/repo" ]
# Terminated mid-run: the EXIT trap still removes the temporary scratch.
# Started directly, not through fxm: `fxm &` would background a subshell, and the TERM would never reach mutate.sh.
FX_SLEEP=3 MUTATE_LIST="$fx/m.yaml" TMPDIR="$tmp/mtmp" "$fx/scripts/mutate.sh" --jobs 1 > "$tmp/term.out" 2>&1 &
pid=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do grep -q 'scratch copy' "$tmp/term.out" 2> /dev/null && break; sleep 0.3; done
sleep 1
kill -TERM "$pid" 2> /dev/null
wait "$pid"; code=$?
scratch=$(sed -n 's/^\[mutate\] scratch copy: //p' "$tmp/term.out")
expect "mutate: terminated, it exits non-zero (got $code)" [ "$code" -ne 0 ]
expect "mutate: terminated, its temporary scratch is removed" [ -n "$scratch" -a ! -e "$scratch" ]

echo
echo "lanes check self-test: $fails failure(s)"
[ "$fails" -eq 0 ]
