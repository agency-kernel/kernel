#!/usr/bin/env bash
# Self-test of scripts/mutate.sh on planted mutations: each outcome is reported as itself (a build error or another
# failure is never "caught"), an entry without `fails_with` is refused, a temporary scratch copy is removed, and a
# reused scratch and target dir never test the previous run's mutant (entry `built`: an mtime-judged build cache),
# parallel runs (--jobs) report what serial ones do, --changed selects only the entries of changed files, and a registry
# directory (tests/mutations.d) loads in file-name order and refuses a duplicate id across files, a stray file, or a
# mapping key repeated in one file (top level or inside an entry). Baselines run once per command, and the --shard parts
# hold every entry once.
set -uo pipefail
# Hermetic: a caller's (or the runner image's) scratch, target or list must not leak into the planted runs; only the
# reuse case below sets MUTATE_SCRATCH and MUTATE_TARGET_DIR, on its own command line.
unset MUTATE_SCRATCH MUTATE_TARGET_DIR MUTATE_LIST
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
D="$ROOT/tests/mutate-selftest"
fail() { echo "mutate self-test: $*" >&2; exit 1; }

out="$(MUTATE_LIST="$D/mutations.yaml" "$ROOT/scripts/mutate.sh" 2>&1)"; rc=$?
[[ $rc -ne 0 ]] || fail "exit 0 although mutations survived:\n$out"
for want in "reads-stdin T0 caught" "caught T1 caught" "build-error T2 build-error" "other-failure T3 failed-otherwise" \
            "survived T4 survived" "stale T5 stale(search-text)" \
            "reads-fd3 T7 caught" "no-file T8 stale(no-file)" "built T6 caught"; do
  grep -qF "  $want" <<<"$out" || fail "missing result '$want' in:\n$out"
done
n="$(grep -c '^  - { id:' "$D/mutations.yaml")"
grep -qF "[mutate] $n of $n selected entries ran" <<<"$out" || fail "not every one of the $n entries ran:\n$out"

first_out="$out"
# --jobs: serial (1) and parallel (2, 3, and the default) runs give the same results, in list order, and the same exit code.
results_of() { sed -n '/^\[mutate\] results$/,/^\[mutate\] [0-9]* of/p' <<<"$1"; }
serial="$(MUTATE_LIST="$D/mutations.yaml" "$ROOT/scripts/mutate.sh" --jobs 1 2>&1)"; src=$?
[[ $src -ne 0 ]] || fail "--jobs 1 exited 0 although mutations survived"
for j in 2 3; do
  par="$(MUTATE_LIST="$D/mutations.yaml" "$ROOT/scripts/mutate.sh" --jobs "$j" 2>&1)"; prc=$?
  [[ $prc -eq $src ]] || fail "--jobs $j exited $prc, serial exited $src"
  [[ "$(results_of "$par")" == "$(results_of "$serial")" ]] || fail "--jobs $j results differ from serial:\n$par\n--- serial:\n$serial"
  grep -qF "[mutate] $j jobs" <<<"$par" || fail "--jobs $j did not run $j jobs:\n$par"
done
[[ "$(results_of "$first_out")" == "$(results_of "$serial")" ]] || fail "default --jobs results differ from serial"
"$ROOT/scripts/mutate.sh" --jobs 0 >/dev/null 2>&1; [[ $? -eq 64 ]] || fail "--jobs 0 was accepted"

# --changed: a fixture repository with three entries on two files; changing one file selects only its entries.
fx="$(mktemp -d)"
mkdir -p "$fx/scripts" "$fx/fx" "$fx/tools/mutations"; cp "$ROOT/scripts/mutate.sh" "$fx/scripts/"
cp "$ROOT"/tools/mutations/{registry,shards}.py "$fx/tools/mutations/"
for f in a b; do printf 'guard=on\n# %s\n' "$f" >"$fx/fx/$f.conf"; done
{ echo "format: mutations/1"; echo "mutations:"
  for e in "a1 a" "a2 a" "b1 b"; do set -- $e
    echo "  - { id: $1, rule: T9, file: fx/$2.conf, search: \"guard=on\", replace: \"guard=off\", run: \"grep -q '^guard=on\$' fx/$2.conf || { echo breached; exit 1; }\", fails_with: breached }"
  done; } >"$fx/tests.yaml"
git_fx() { git -C "$fx" -c user.name=t -c user.email=t@example.com "$@"; }
git_fx init -q; git_fx add -A; git_fx commit -qm base; git_fx tag base
echo "# touched" >>"$fx/fx/a.conf"; git_fx commit -qam "touch a"
fxm() { MUTATE_LIST="$fx/tests.yaml" "$fx/scripts/mutate.sh" "$@"; }
listed="$(fxm --changed base --list | awk '{print $1}' | tr '\n' ' ')"
[[ "$listed" == "a1 a2 " ]] || fail "--changed base listed '$listed', wanted 'a1 a2 '"
[[ "$(fxm --list | wc -l)" -eq 3 ]] || fail "without --changed all three entries are listed"
for j in 1 2; do
  out="$(fxm --changed base --jobs "$j" 2>&1)" || fail "--changed --jobs $j failed:\n$out"
  grep -qF "[mutate] 2 of 2 selected entries ran" <<<"$out" && ! grep -q "b1 T9" <<<"$out" || fail "--changed --jobs $j ran the wrong entries:\n$out"
done
out="$(fxm --changed HEAD 2>&1)" || fail "--changed with nothing changed must exit 0:\n$out"
grep -q "nothing to prove" <<<"$out" || fail "no 'nothing to prove' message:\n$out"
fxm --changed no-such-ref >/dev/null 2>&1; [[ $? -eq 2 ]] || fail "an unknown base must exit 2"
fxm --changed base --only b1 >/dev/null 2>&1; [[ $? -eq 0 ]] || fail "--changed with --only of an unchanged entry must select nothing and exit 0"
echo "# touched" >>"$fx/fx/b.conf"; git_fx commit -qam "touch b"
[[ "$(fxm --changed base --check | tail -1)" == "[mutate] 3 of 3 entries apply" ]] || fail "--changed --check after touching both files"

# Baselines: each distinct command runs once, first, on the unmutated copy; a failing one fails every entry that shares it
# and no other. The planted commands count their runs in a file outside the copies.
{ echo "format: mutations/1"; echo "mutations:"
  for e in "s1 a good" "s2 b bad" "s3 b good"; do set -- $e
    if [[ $3 == good ]]; then run="echo good >>$fx/runs; grep -q '^guard=on\$' fx/a.conf && grep -q '^guard=on\$' fx/b.conf || { echo breached; exit 1; }"
    else run="echo bad >>$fx/runs; echo breached; exit 1"; fi
    echo "  - { id: $1, rule: T9, file: fx/$2.conf, search: \"guard=on\", replace: \"guard=off\", run: \"$run\", fails_with: breached }"
  done; } >"$fx/base.yaml"
rm -f "$fx/runs"
out="$(MUTATE_LIST="$fx/base.yaml" "$fx/scripts/mutate.sh" --jobs 1 2>&1)" && fail "a failing baseline exited 0:\n$out"
for want in "s1 T9 caught" "s2 T9 baseline-failed" "s3 T9 caught" "baselines: 2 commands for 3 entries"; do
  grep -qF "$want" <<<"$out" || fail "baselines: no '$want' in:\n$out"
done
[[ "$(tr '\n' ' ' <"$fx/runs")" == "good bad good good " ]] || fail "baselines ran as '$(tr '\n' ' ' <"$fx/runs")', wanted each command once, then the mutants"

# --shard K/N: the parts run every entry once (the whole registry's parts: tools/ci/selftest.py); a bad part is refused.
for bad in 3/3 1 x/2 -1/2 1/0; do
  "$ROOT/scripts/mutate.sh" --ci --list --shard "$bad" >/dev/null 2>&1; [[ $? -eq 64 ]] || fail "--shard $bad was accepted"
done
sharded="$(for k in 0 1 2; do MUTATE_LIST="$fx/tests.yaml" "$fx/scripts/mutate.sh" --shard "$k/3" --jobs 1 2>&1; done)" || fail "--shard run failed:\n$sharded"
[[ "$(grep -cE '^  (a1|a2|b1) T9 caught$' <<<"$sharded")" -eq 3 ]] || fail "--shard: the 3 parts did not run the 3 entries:\n$sharded"

out="$first_out"
scratch="$(sed -n 's/^\[mutate\] scratch copy: //p' <<<"$out")"
[[ -n "$scratch" && ! -e "$scratch" ]] || fail "temporary scratch copy $scratch was not removed"
grep -q '^guard=on$' "$D/wall.conf" || fail "the repository file was changed"

tmp="$(mktemp)"; reuse="$(mktemp -d)"; trap 'rm -rf "$tmp" "$reuse" "$fx"' EXIT
# Two runs on one scratch and one target dir: the second baseline must build the restored file, not reuse the
# binary the first run built from the mutant.
for n in 1 2; do
  out="$(MUTATE_LIST="$D/mutations.yaml" MUTATE_SCRATCH="$reuse/scratch" MUTATE_TARGET_DIR="$reuse/target" \
    "$ROOT/scripts/mutate.sh" --only built 2>&1)" || fail "run $n on a reused target dir:\n$out"
  grep -qF "  built T6 caught" <<<"$out" || fail "run $n on a reused target dir: not caught:\n$out"
done
sed 's/, fails_with: "wall breached"//' "$D/mutations.yaml" >"$tmp"
out="$(MUTATE_LIST="$tmp" "$ROOT/scripts/mutate.sh" --only caught 2>&1)" && fail "an entry without fails_with was accepted"
grep -q "fails_with is required" <<<"$out" || fail "no 'fails_with is required' message:\n$out"
out="$(MUTATE_LIST="$D/mutations.yaml" "$ROOT/scripts/mutate.sh" --ci --only caught 2>&1)" || fail "--only caught failed:\n$out"
sed 's/run: tests/ci: false, run: tests/; s/run: "/ci: false, run: "/' "$D/mutations.yaml" >"$tmp"
out="$(MUTATE_LIST="$tmp" "$ROOT/scripts/mutate.sh" --ci 2>&1)" && fail "zero selected entries exited 0"
grep -q "no entries selected" <<<"$out" || fail "no 'no entries selected' message:\n$out"
# A registry directory: entries in file-name order, then their order in the file; an id
# in two files, a file that is not *.yaml, a file without entries and a missing directory are refused.
rd="$fx/registry.d"; mkdir -p "$rd"
reg_entry() { echo "  - { id: $1, rule: T9, file: fx/$2.conf, search: \"guard=on\", replace: \"guard=off\", run: \"true\", fails_with: breached }"; }
reg_file() { local f="$1"; shift; { echo "format: mutations/1"; echo "mutations:"; for e in "$@"; do reg_entry $e; done; } >"$rd/$f"; }
reg_file b.yaml "b1 b" "b0 b"; reg_file a.yaml "a2 a" "a1 a"; echo "# notes" >"$rd/README.md"
rdm() { MUTATE_LIST="$rd" "$fx/scripts/mutate.sh" "$@"; }
order="$(rdm --list | awk '{print $1}' | tr '\n' ' ')"
[[ "$order" == "a2 a1 b1 b0 " ]] || fail "a registry directory listed '$order', wanted 'a2 a1 b1 b0 ' (file name, then position)"
[[ "$(rdm --check | tail -1)" == "[mutate] 4 of 4 entries apply" ]] || fail "--check on a registry directory"
reg_file c.yaml "a1 b"
out="$(rdm --check 2>&1)" && fail "a duplicate id across files passed --check"
grep -qF "mutation a1 listed twice: a.yaml and c.yaml" <<<"$out" || fail "no duplicate message naming both files:\n$out"
rm "$rd/c.yaml"; cp "$rd/a.yaml" "$rd/z.yml"
out="$(rdm --check 2>&1)" && fail "a .yml file in the registry directory was accepted (its entries would be skipped)"
grep -qF "only *.yaml files" <<<"$out" || fail "no message for a stray file:\n$out"
rm "$rd/z.yml"; echo "format: mutations/1" >"$rd/e.yaml"
out="$(rdm --check 2>&1)" && fail "a registry file without entries was accepted"
grep -qF "must be a non-empty list" <<<"$out" || fail "no message for a file without entries:\n$out"
rm "$rd/e.yaml"
# A repeated mapping key is refused, not resolved to its last value: a second top-level `mutations:` would silently drop
# the first block's entries, and a field given twice in one entry would silently lose one of its values.
{ echo "format: mutations/1"; echo "mutations:"; reg_entry d1 a; echo "mutations:"; reg_entry d2 a; } >"$rd/d.yaml"
out="$(rdm --check 2>&1)" && fail "a registry file with two top-level mutations: keys was accepted:\n$out"
grep -qF "d.yaml:4: key \`mutations\` repeated (first on line 2)" <<<"$out" || fail "no message naming the repeated top-level key:\n$out"
{ echo "format: mutations/1"; echo "mutations:"; echo "  - id: d1"; echo "    rule: T9"; echo "    file: fx/a.conf"
  echo '    search: "guard=on"'; echo '    search: "# a"'; echo '    replace: "x"'; echo '    run: "true"'; echo "    fails_with: breached"; } >"$rd/d.yaml"
out="$(rdm --check 2>&1)" && fail "a field repeated inside one entry was accepted:\n$out"
grep -qF "d.yaml:7: key \`search\` repeated (first on line 6)" <<<"$out" || fail "no message naming the repeated field:\n$out"
rm "$rd/d.yaml"
out="$(MUTATE_LIST="$fx/no-such.d" "$fx/scripts/mutate.sh" --check 2>&1)" && fail "a missing registry was accepted"
echo "mutate self-test: ok"
