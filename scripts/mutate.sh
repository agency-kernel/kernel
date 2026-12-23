#!/usr/bin/env bash
# Mutation runner (rule S13): for each entry of the registry tests/mutations.d/*.yaml (tools/mutations/registry.py:
# file-name order, then position; an id in two files is refused), in a scratch copy of the repository,
#   1. run its test unmutated (must pass: a check that fails anyway proves nothing), unless --no-baseline. All
#      baselines run first, on the untouched copy, and entries with the same command share one run: the tree is built
#      once for them, not once per entry;
#   2. apply the search/replace (the search text must occur exactly once);
#   3. run the test again: it must fail with `fails_with` in its output, and no build or load error;
#      a run (baseline or mutated) whose test runners report that no test ran is refused (`no-tests`), never a pass
#      (cargo: 0 passed and 0 failed; node: only files in which no test ran, see no_tests);
#   4. restore the file.
# Usage: scripts/mutate.sh [--ci] [--only id[,id…]] [--changed <base>] [--shard K/N] [--jobs N] [--no-baseline] [--list] [--check]
#   --ci   skip entries marked `ci: false` (heavy stacks that run on the shared runner only).
#   --changed <base>  only the entries whose `file` changed between <base> and HEAD (git diff --name-only <base>...HEAD).
#            None changed: nothing to prove, exit 0 (without --changed, no selected entry is an error).
#   --shard K/N  only part K (from 0) of the selected entries cut in N parts of about equal cost, in build order
#            (tools/mutations/shards.py). The N parts hold every selected entry once. An empty part lists nothing; run, it
#            is an error like any empty selection.
#   --jobs N  run N entries at a time (default 2, the shared runner's two job slots; --jobs 1 is serial). Each job has
#            its own scratch copy and cargo target dir, so mutations never clash; results are the same as serial ones.
#   --check  only check that every selected entry's file exists and its search text occurs exactly once there,
#            and that no `fails_with` of the registry is generic or shared (tools/mutations/fails_with.py)
#            (seconds, no build): run it after moving code.
# Env: MUTATE_LIST (a registry directory or one file; default tests/mutations.d); KERNEL_TEST_DB for `needs: [db]` entries (an admin URL to a throwaway Postgres 17);
#      MUTATE_SCRATCH (scratch dir, default a temp dir removed at the end; a given one keeps its logs, and its builds
#      too only with MUTATE_TARGET_DIR), MUTATE_TARGET_DIR (cargo target, default in the scratch;
#      with --jobs N > 1 each job uses <dir>/jN).
# Exit 0 only if every selected mutation was caught.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LIST="${MUTATE_LIST:-$ROOT/tests/mutations.d}"
CI=0; ONLY=""; BASELINE=1; LIST_ONLY=0; CHECK_ONLY=0; CHANGED_BASE=""; SHARD=""; JOBS=2
while [[ $# -gt 0 ]]; do
  case "$1" in
    --ci) CI=1 ;;
    --only) ONLY="$2"; shift ;;
    --changed) CHANGED_BASE="${2:?--changed needs a base}"; shift ;;
    --shard) SHARD="${2:?--shard needs K/N}"; shift ;;
    --jobs) JOBS="${2:?--jobs needs a number}"; shift ;;
    --no-baseline) BASELINE=0 ;;
    --list) LIST_ONLY=1 ;;
    --check) CHECK_ONLY=1 ;;
    *) echo "unknown option $1" >&2; exit 64 ;;
  esac
  shift
done
[[ "$JOBS" =~ ^[1-9][0-9]*$ ]] || { echo "--jobs needs a positive number, got '$JOBS'" >&2; exit 64; }
[[ -z "$SHARD" || ( "$SHARD" =~ ^([0-9]+)/([0-9]+)$ && 10#${BASH_REMATCH[1]} -lt 10#${BASH_REMATCH[2]} ) ]] \
  || { echo "--shard needs K/N with K from 0 to N-1, got '$SHARD'" >&2; exit 64; }

# Files changed between the base and HEAD (three dots: this branch's own changes, not what main gained since).
CHANGED_FILES=""
if [[ -n "$CHANGED_BASE" ]]; then
  CHANGED_FILES="$(git -C "$ROOT" diff --name-only "$CHANGED_BASE...HEAD" --)" \
    || { echo "[mutate] git diff $CHANGED_BASE...HEAD failed (is the base a known ref?)" >&2; exit 2; }
fi
export CHANGED_ON="$([[ -n "$CHANGED_BASE" ]] && echo 1 || echo 0)" CHANGED_FILES

# Entries as JSON lines (python3 with PyYAML: present on the CI image and the shared runner).
entries() {
  python3 - "$LIST" "$CI" "$ONLY" "$ROOT/tools/mutations" "$SHARD" <<'PY'
import json, os, sys
sys.path.insert(0, sys.argv[4])
import registry
try:
    entries = registry.load(sys.argv[1])  # format, allowed files and unique ids across files
except registry.RegistryError as e:
    sys.exit(f"[mutate] {e}")
ci, only = sys.argv[2] == "1", [x for x in sys.argv[3].split(",") if x]
changed_on, changed = os.environ["CHANGED_ON"] == "1", set(os.environ["CHANGED_FILES"].split("\n"))
ids, chosen = set(), []
for m in entries:
    for k in ("id", "rule", "file", "search", "replace", "run", "fails_with"):
        assert m.get(k), f"mutation {m.get('id')}: {k} is required"
    ids.add(m["id"])
    if only and m["id"] not in only:
        continue
    if ci and m.get("ci", True) is False:
        continue
    if changed_on and m["file"] not in changed:
        continue
    chosen.append(m)
missing = set(only) - ids
assert not missing, f"unknown mutation ids: {missing}"
if sys.argv[5]:
    import shards
    k, n = map(int, sys.argv[5].split("/"))
    chosen = shards.split(chosen, n)[k]
for m in chosen:
    print(json.dumps(m))
PY
}

field() { python3 -c 'import json,sys; v=json.loads(sys.argv[1]).get(sys.argv[2]); print("" if v is None else (" ".join(v) if isinstance(v, list) else v))' "$1" "$2"; }

# Validate the whole list first (a missing field stops the run before any copy is made).
entries >/dev/null || { echo "[mutate] $LIST is invalid" >&2; exit 2; }

if [[ $LIST_ONLY -eq 1 ]]; then
  entries | python3 -c 'import json,sys
for l in sys.stdin:
    m = json.loads(l)
    print("%-26s %-5s %s  ->  %s" % (m["id"], m["rule"], m["file"], m["run"]))'
  exit 0
fi

if [[ $CHECK_ONLY -eq 1 ]]; then
  entries | python3 -c 'import json, os, sys
root, bad, n = sys.argv[1], 0, 0
for l in sys.stdin:
    m, n = json.loads(l), n + 1
    p = os.path.join(root, m["file"])
    c = open(p, encoding="utf-8").read().count(m["search"]) if os.path.isfile(p) else -1
    if c != 1:
        bad += 1
        print("  %s: %s" % (m["id"], "no file " + m["file"] if c < 0 else "search text occurs %d times in %s" % (c, m["file"])))
print("[mutate] %d of %d entries apply" % (n - bad, n))
sys.exit(1 if bad else 0)' "$ROOT" && applies=0 || applies=$?
  # fails_with names the wall's own assertion: not a line any failing test prints, not another entry's (whole registry,
  # whatever --only / --ci / --changed selected; tools/mutations/fails_with.py).
  python3 "$ROOT/tools/mutations/fails_with.py" "$LIST" && own=0 || own=$?
  exit $(( applies > own ? applies : own ))
fi

# A read loop, not mapfile: bash 3.2 (macOS) has no mapfile.
ENTRIES=()
while IFS= read -r line; do ENTRIES+=("$line"); done < <(entries)
if [[ ${#ENTRIES[@]} -eq 0 ]]; then
  if [[ -n "$CHANGED_BASE" ]]; then echo "[mutate] no entry's file changed since $CHANGED_BASE: nothing to prove"; exit 0; fi
  echo "[mutate] no entries selected (check --only and --ci)" >&2; exit 1
fi
expected=${#ENTRIES[@]}
(( JOBS > expected )) && JOBS=$expected
for m in "${ENTRIES[@]}"; do
  if [[ "$(field "$m" needs)" == *db* && -z "${KERNEL_TEST_DB:-}" ]]; then
    echo "[mutate] $(field "$m" id) needs a database: set KERNEL_TEST_DB" >&2; exit 2
  fi
done

# Scratch builds are removed when the run ends, however it ends (a full disk once killed a lane's linker): a temporary
# scratch goes whole; a caller's MUTATE_SCRATCH keeps its logs and loses its repo copies and target dirs, unless
# MUTATE_TARGET_DIR is set too (warm builds on purpose: the caller owns both and keeps them). A temporary scratch is
# named mutate-scratch.* so tools/lanes/disk.sh can name one a killed run (SIGKILL) left behind.
if [[ -n "${MUTATE_SCRATCH:-}" ]]; then
  SCRATCH="$MUTATE_SCRATCH"  # kept: the caller owns it (logs stay for reading)
  if [[ -z "${MUTATE_TARGET_DIR:-}" ]]; then
    trap 'rm -rf "$SCRATCH/repo" "$SCRATCH/target" "$SCRATCH"/j*/repo "$SCRATCH"/j*/target' EXIT
  fi
else
  SCRATCH="$(mktemp -d "${TMPDIR:-/tmp}/mutate-scratch.XXXXXX")"
  trap 'rm -rf "$SCRATCH"' EXIT
fi
# Interrupted or terminated: exit, so the EXIT trap above still cleans up.
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir -p "$SCRATCH"
echo "[mutate] scratch copy: $SCRATCH"
rm -rf "$SCRATCH/res" "$SCRATCH/out"; mkdir -p "$SCRATCH/res" "$SCRATCH/out"

prepare_copy() { # dest: a scratch copy of the repository with shared dependencies
  local dest="$1"; mkdir -p "$dest"
  # --checksum --no-times: a file is copied only when its content differs, and a copied file gets the current time.
  # Never the source's mtime: a reused scratch holds files the last run mutated and built (MUTATE_SCRATCH with
  # MUTATE_TARGET_DIR); copying back an mtime older than that build would leave cargo's fingerprints "fresh" and the
  # next run would test the previous mutant's binary (tests/mutate-selftest/run.sh, reused target dir).
  rsync -a --checksum --no-times --delete --exclude .git --exclude target --exclude node_modules --exclude .local \
    --exclude results "$ROOT/" "$dest/"
  # Dependencies are shared, never copied: each node_modules becomes a real directory of absolute links to the
  # installed packages, except relative links (npm workspace packages, .bin), which are kept relative so they resolve
  # to the scratch copy's own sources. Linking the whole node_modules would make `@pkg/compiler` resolve to the
  # unmutated tree, and every mutation of a workspace package would survive.
  ( cd "$ROOT" && find . -path ./target -prune -o -name node_modules \( -type d -o -type l \) -prune -print ) | while read -r d; do
    rm -rf "${dest:?}/$d"  # links only (a link or a directory of links from an earlier run); never followed
    python3 - "$(readlink -f "$ROOT/$d")" "$dest/$d" <<'PY'
import os, sys
src, dst = sys.argv[1:3]
assert not os.path.lexists(dst), f"{dst} still exists"
def mirror(s, d):
    os.makedirs(d, exist_ok=True)
    for n in os.listdir(s):
        sp, dp = os.path.join(s, n), os.path.join(d, n)
        if os.path.islink(sp) and not os.path.isabs(os.readlink(sp)):
            os.symlink(os.readlink(sp), dp)  # workspace package or .bin entry: stays relative
        elif (n.startswith("@") or n == ".bin") and os.path.isdir(sp) and not os.path.islink(sp):
            mirror(sp, dp)  # scope directory: its entries may be workspace links
        else:
            os.symlink(os.path.realpath(sp), dp)
mirror(src, dst)
PY
  done
}

apply() { # file search replace -> exit 3 unless the search text occurs exactly once (in $REPO)
  python3 - "$REPO/$1" "$2" "$3" <<'PY'
import sys
p, s, r = sys.argv[1:4]
t = open(p, encoding="utf-8").read()
n = t.count(s)
if n != 1:
    print(f"search text occurs {n} times in {p}", file=sys.stderr)
    sys.exit(3)
open(p, "w", encoding="utf-8").write(t.replace(s, r))
PY
}

run_in() { # dir command log; no stdin and no fd 3, so a test cannot read (and swallow) anything of ours
  ( cd "$REPO/$1" && bash -c "$2" ) </dev/null 3<&- >"$3" 2>&1
}

no_tests() { # log -> exit 0 if its test runners report that no test ran at all (cargo, node --test); a log with no
  # runner summary is not judged (exit 1). A run of 0 tests passes whatever the mutation did: never counted as a pass.
  # Node counts a file in which no test ran (a name filter that matches nothing, or no test in it) as one passing
  # test named after the file: `ok 1 - x.test.ts` (TAP) or `✔ x.test.ts (12ms)` (spec, node 24's default), with
  # `# tests 1` or `ℹ tests 1`. Those top-level file entries are taken off node's count.
  python3 - "$1" <<'PY'
import re, sys
t = open(sys.argv[1], encoding="utf-8", errors="replace").read()
cargo = [int(a) + int(b) for a, b in re.findall(r"test result: \w+\. (\d+) passed; (\d+) failed", t)]
node = [int(n) for n in re.findall(r"^(?:#|\u2139) tests (\d+)$", t, re.M)]
files = len(re.findall(r"^(?:ok \d+ - |\u2714 )\S+\.test\.[cm]?[jt]sx?(?: \(.*\))?$", t, re.M))
seen = cargo + node
sys.exit(0 if seen and sum(seen) - files <= 0 else 1)
PY
}

# A failure for one of these reasons says nothing about the wall: never counted as caught.
BUILD_ERRORS='error\[E[0-9]{4}\]|error: could not compile|ERR_MODULE_NOT_FOUND|Cannot find module|SyntaxError: |TransformError'

# Seconds cargo spent building, from its own "Finished ... in 1m 02.34s" lines (0 for a test that builds nothing).
build_seconds() {
  sed -nE 's/.*target\(s\) in (([0-9]+)m )?([0-9]+)(\.[0-9]+)?s.*/\2 \3/p' "$1" | awk '{ s += NF == 2 ? $1 * 60 + $2 : $1 } END { print s + 0 }'
}

# Where the baseline of an entry's command is kept: this path plus .ok or .failed, and .log.
baseline_of() { echo "$BASE/$(printf '%s\n%s' "$(field "$1" dir)" "$(field "$1" run)" | cksum | tr ' ' '-')"; }

run_baselines() { # entry-json...: each distinct command once, on the unmutated copy $REPO
  local m b dir n=0 t0=$SECONDS t1
  rm -rf "$BASE"; mkdir -p "$BASE"
  echo "[mutate] baselines of $# entries"
  for m in "$@"; do
    b="$(baseline_of "$m")"
    [[ -e "$b.ok" || -e "$b.failed" ]] && continue
    dir=$(field "$m" dir); n=$((n + 1)); t1=$SECONDS
    if run_in "${dir:-.}" "$(field "$m" run)" "$b.log"; then : >"$b.ok"; else : >"$b.failed"; fi
    (( SECONDS - t1 >= 60 )) && echo "  slow: $((SECONDS - t1)) s, $(field "$m" run)"
  done
  echo "[mutate] baselines: $n commands for $# entries in $((SECONDS - t0)) s"
}

run_entry() { # index entry-json: runs one entry in $REPO, prints its report, records "<id> <rule> <outcome>" in res/<index>
  local idx="$1" m="$2" id rule file search replace cmd dir fails_with log rc outcome base t0
  id=$(field "$m" id); rule=$(field "$m" rule); file=$(field "$m" file)
  search=$(field "$m" search); replace=$(field "$m" replace); cmd=$(field "$m" run)
  dir=$(field "$m" dir); fails_with=$(field "$m" fails_with)
  dir="${dir:-.}"
  log="$SCRATCH/$id"
  echo "[mutate] $id ($rule): $file"
  if [[ $BASELINE -eq 1 ]]; then
    base="$(baseline_of "$m")"
    if [[ ! -e "$base.ok" ]]; then
      echo "  baseline FAILED (the test fails without the mutation): $base.log"
      tail -n 20 "$base.log" | sed 's/^/    /'
      echo "$id $rule baseline-failed" >"$SCRATCH/res/$idx"; return
    fi
    if no_tests "$base.log"; then
      echo "  baseline ran no test (a filter or feature that selects nothing?), which proves nothing: $base.log"
      echo "$id $rule no-tests" >"$SCRATCH/res/$idx"; return
    fi
  fi
  if [[ ! -f "$REPO/$file" ]]; then
    echo "  no file $file"
    echo "$id $rule stale(no-file)" >"$SCRATCH/res/$idx"; return
  fi
  cp "$REPO/$file" "$log.orig"
  if ! apply "$file" "$search" "$replace"; then
    echo "$id $rule stale(search-text)" >"$SCRATCH/res/$idx"; return
  fi
  t0=$SECONDS
  set +e
  run_in "$dir" "$cmd" "$log.mutated.log"; rc=$?
  set -e
  cp "$log.orig" "$REPO/$file"
  if [[ $rc -eq 0 ]] && no_tests "$log.mutated.log"; then
    echo "  ran no test (a filter or feature that selects nothing?), which proves nothing: $log.mutated.log"
    outcome=no-tests
  elif [[ $rc -eq 0 ]]; then
    echo "  SURVIVED: the test passed with the protection removed ($log.mutated.log)"
    outcome=survived
  elif grep -Eq -- "$BUILD_ERRORS" "$log.mutated.log"; then
    echo "  failed to build or load, which proves nothing: $log.mutated.log"
    grep -Em 5 -- "$BUILD_ERRORS" "$log.mutated.log" | sed 's/^/    /'
    outcome=build-error
  elif ! grep -Eq -- "$fails_with" "$log.mutated.log"; then
    echo "  failed, but not with /$fails_with/ (compile error?): $log.mutated.log"
    tail -n 20 "$log.mutated.log" | sed 's/^/    /'
    outcome=failed-otherwise
  else
    echo "  caught (exit $rc)"
    outcome=caught
  fi
  echo "  time: $((SECONDS - t0)) s, $(build_seconds "$log.mutated.log") s of it building"
  echo "$id $rule $outcome" >"$SCRATCH/res/$idx"
}

if [[ $JOBS -eq 1 ]]; then
  # Serial: one copy at <scratch>/repo, output as it happens.
  REPO="$SCRATCH/repo"
  prepare_copy "$REPO"
  export CARGO_TARGET_DIR="${MUTATE_TARGET_DIR:-$SCRATCH/target}"
  BASE="$SCRATCH/base"
  if [[ $BASELINE -eq 1 ]]; then run_baselines "${ENTRIES[@]}"; fi
  for i in "${!ENTRIES[@]}"; do run_entry "$i" "${ENTRIES[$i]}"; done
else
  # Parallel: worker k owns a copy at <scratch>/jk/repo and its own cargo target dir, and runs entries k, k+N, ...
  # Reports are kept per entry and printed in list order once every worker is done.
  echo "[mutate] $JOBS jobs"
  pids=()
  for ((k = 0; k < JOBS; k++)); do
    (
      REPO="$SCRATCH/j$k/repo"
      prepare_copy "$REPO"
      export CARGO_TARGET_DIR="${MUTATE_TARGET_DIR:+$MUTATE_TARGET_DIR/j$k}"
      CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$SCRATCH/j$k/target}"
      BASE="$SCRATCH/j$k/base"
      if [[ $BASELINE -eq 1 ]]; then
        mine=()
        for ((i = k; i < expected; i += JOBS)); do mine+=("${ENTRIES[$i]}"); done
        run_baselines "${mine[@]}" >"$SCRATCH/out/baselines-$k.txt" 2>&1
      fi
      for ((i = k; i < expected; i += JOBS)); do run_entry "$i" "${ENTRIES[$i]}" >"$SCRATCH/out/$i.txt" 2>&1; done
    ) &
    pids+=($!)
  done
  for p in "${pids[@]}"; do wait "$p" || true; done  # a worker that died leaves its entries without a result: caught below
  cat "$SCRATCH"/out/baselines-*.txt 2>/dev/null || true
  for ((i = 0; i < expected; i++)); do cat "$SCRATCH/out/$i.txt" 2>/dev/null || true; done
fi

results=(); failed=0
for ((i = 0; i < expected; i++)); do
  [[ -f "$SCRATCH/res/$i" ]] || continue
  r="$(cat "$SCRATCH/res/$i")"; results+=("$r")
  [[ "$r" == *" caught" ]] || failed=1
done
echo
echo "[mutate] results"
printf '  %s\n' "${results[@]}"
# Every selected entry gets a result: a run that silently skips entries must never pass.
if [[ ${#results[@]} -ne $expected ]]; then
  echo "[mutate] ran ${#results[@]} of $expected selected entries: some were skipped" >&2
  exit 1
fi
echo "[mutate] $expected of $expected selected entries ran"
exit $failed
