#!/usr/bin/env python3
"""Run every generator of tools/regen/generated.toml in order; with --check, fail when a committed generated file
differs from what its generator writes (ADR 028 point 3). Entry point: tools/regen.sh.

    tools/regen.sh                 # rewrite every generated file (after a merge: take main's side, then this)
    tools/regen.sh --check         # read-only: exit 1 naming each stale file with a diff stat; the tree is restored
    tools/regen.sh --only a,b      # only these generators (names from generated.toml)
    tools/regen.sh --spikes        # also the spikes' generators (their own builds; their workflows check them too)
    tools/regen.sh --list          # the inventory: generator, outputs, what to do after a merge

--check runs a generator's read-only `check` command when it has one; otherwise it runs the generator, compares
every output with what was there before, and puts the original bytes back (always: also when a generator crashes,
cannot start, or the run is interrupted). Exit 0 fresh, 1 stale, 2 a generator failed or the arguments are wrong.

A generator must prove it ran: it fails when it cannot start, when a `cargo test` run reports no test passed (a
renamed test makes the filter match nothing and cargo still exits 0), or when a declared output without a glob is
missing afterwards. With `authoritative = true` the files matching its globs are removed before it runs, so a file
it no longer writes (an orphan) shows as "deleted": stale in --check, removed in write mode.
"""
from __future__ import annotations

import argparse
import difflib
import glob
import os
import re
import subprocess
import sys
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CONFIG = Path(__file__).resolve().parent / "generated.toml"
KEYS = {"name", "run", "env", "cwd", "outputs", "from", "after_merge", "scope", "check", "run_if", "authoritative"}
GLOB = set("*?[")
AFTER_MERGE = {"regenerate", "append", "redo"}
SCOPES = {"root", "spike"}


def load(path: Path) -> list[dict]:
    gens = tomllib.loads(path.read_text()).get("generator", [])
    names = set()
    for g in gens:
        unknown = set(g) - KEYS
        missing = {"name", "run", "outputs", "after_merge", "scope"} - set(g)
        if unknown or missing:
            raise SystemExit(f"regen: {path}: generator {g.get('name')!r}: unknown {sorted(unknown)}, "
                             f"missing {sorted(missing)}")
        if g["after_merge"] not in AFTER_MERGE or g["scope"] not in SCOPES:
            raise SystemExit(f"regen: {path}: {g['name']}: after_merge must be one of {sorted(AFTER_MERGE)}, "
                             f"scope one of {sorted(SCOPES)}")
        if not isinstance(g.get("authoritative", False), bool):
            raise SystemExit(f"regen: {path}: {g['name']}: authoritative must be true or false")
        if g["name"] in names:
            raise SystemExit(f"regen: {path}: generator {g['name']} listed twice")
        names.add(g["name"])
    return gens


def outputs(root: Path, g: dict) -> dict[str, bytes]:
    """Current bytes of every file the generator owns (globs resolved now, so a newly written file counts)."""
    found = {}
    for pat in g["outputs"]:
        for p in sorted(glob.glob(pat, root_dir=root)):
            if (root / p).is_file():
                found[p] = (root / p).read_bytes()
    return found


def mtimes(root: Path, paths) -> dict[str, tuple[int, int]]:
    """(atime_ns, mtime_ns) of each file, to put back on the ones a run leaves with the same bytes."""
    return {p: ((st := (root / p).stat()).st_atime_ns, st.st_mtime_ns) for p in paths}


def keep_times(root: Path, before: dict[str, bytes], times: dict[str, tuple[int, int]]) -> None:
    """A file whose bytes a run did not change keeps its time. A generator rewrites its outputs even when nothing
    changed, and cargo rebuilds on mtime: an unchanged pack file or migrations.lock with a new mtime made every
    later build recompile manifest, kernel and server (about 115 s per check.sh, measured 3 Dec)."""
    for p, data in before.items():
        f = root / p
        if p in times and f.is_file() and f.read_bytes() == data:
            os.utime(f, ns=times[p])


def run(root: Path, g: dict, argv: list[str]) -> tuple[int, str]:
    """Exit code and output; a command that cannot start is exit 127 (a failed generator, never "stale")."""
    env = {**os.environ, **g.get("env", {})}
    cwd = root / g.get("cwd", ".")
    if argv and argv[0] == "python3":  # the interpreter regen runs on (>= 3.11, picked by regen.sh), not PATH's
        argv = [sys.executable, *argv[1:]]
    try:
        p = subprocess.run(argv, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    except OSError as e:
        return 127, f"cannot start `{argv[0] if argv else ''}`: {e}"
    return p.returncode, p.stdout


def unproven(root: Path, g: dict, out: str) -> str | None:
    """Why a generator that exited 0 did not prove it wrote its outputs, or None."""
    argv = g["run"]
    if argv and Path(argv[0]).name == "cargo" and "test" in argv[1:]:
        passed = sum(int(n) for n in re.findall(r"^test result: \w+\. (\d+) passed", out, re.M))
        if passed == 0:
            return "`cargo test` ran no test (the filter matches nothing: was the test renamed?)"
    missing = [o for o in g["outputs"] if not GLOB & set(o) and not (root / o).is_file()]
    if missing:
        return f"it exited 0 but did not write {', '.join(missing)}"
    return None


def stat(old: bytes | None, new: bytes | None) -> str:
    if old is None:
        return "new file"
    if new is None:
        return "deleted"
    a = old.decode(errors="replace").splitlines()
    b = new.decode(errors="replace").splitlines()
    plus = minus = 0
    for line in list(difflib.unified_diff(a, b, lineterm="", n=0))[2:]:  # past the ---/+++ header only
        if line.startswith("+"):
            plus += 1
        elif line.startswith("-"):
            minus += 1
    return f"+{plus} -{minus} lines" if plus or minus else "bytes differ (line endings or final newline)"


def changes(before: dict[str, bytes], after: dict[str, bytes]) -> list[tuple[str, str]]:
    return [(p, stat(before.get(p), after.get(p))) for p in sorted(set(before) | set(after))
            if before.get(p) != after.get(p)]


def restore(root: Path, before: dict[str, bytes], after: dict[str, bytes]) -> None:
    for p, data in before.items():
        if after.get(p) != data:
            (root / p).write_bytes(data)
    for p in set(after) - set(before):
        (root / p).unlink()


def tail(out: str, n: int = 25) -> str:
    lines = out.rstrip().splitlines()
    return "\n".join("      " + line for line in lines[-n:])


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="tools/regen.sh", description=__doc__.split("\n\n")[0])
    ap.add_argument("--check", action="store_true", help="read-only: fail when a generated file is stale")
    ap.add_argument("--only", default="", help="comma-separated generator names")
    ap.add_argument("--spikes", action="store_true", help="also the spikes' generators")
    ap.add_argument("--list", action="store_true", help="print the inventory and exit")
    ap.add_argument("--config", type=Path, default=CONFIG, help=argparse.SUPPRESS)
    ap.add_argument("--root", type=Path, default=ROOT, help=argparse.SUPPRESS)
    a = ap.parse_args(argv)
    root = a.root.resolve()
    gens = load(a.config)
    only = {n for n in a.only.split(",") if n}
    if only - {g["name"] for g in gens}:
        print(f"regen: unknown generator(s): {', '.join(sorted(only - {g['name'] for g in gens}))}", file=sys.stderr)
        return 2
    if a.list:
        for g in gens:
            print(f"{g['name']}  [{g['scope']}, after a merge: {g['after_merge']}]\n"
                  f"    run:     {' '.join(g['run'])}" + (f"  (in {g['cwd']})" if "cwd" in g else "") +
                  (f"\n    check:   {' '.join(g['check'])}" if "check" in g else "") +
                  "".join(f"\n    output:  {o}" for o in g["outputs"]))
        return 0
    chosen = [g for g in gens if (g["name"] in only if only else (g["scope"] == "root" or a.spikes))]
    stale: list[str] = []
    failed: list[str] = []
    for g in chosen:
        t0 = time.monotonic()
        name = g["name"]
        if a.check and "check" in g:
            code, out = run(root, g, g["check"])
            took = f"{time.monotonic() - t0:.1f}s"
            if code == 0:
                print(f"regen: {name}: fresh ({took})")
            else:
                print(f"regen: {name}: STALE ({took}, `{' '.join(g['check'])}` exit {code}):\n{tail(out)}")
                stale.append(name)
            continue
        if not a.check and "run_if" in g and run(root, g, g["run_if"])[0] != 0:
            print(f"regen: {name}: skipped (`{' '.join(g['run_if'])}` says there is nothing to regenerate)")
            continue
        before = outputs(root, g)
        times = mtimes(root, before)
        code, out, after = 2, "", before
        try:
            if g.get("authoritative"):
                for p in before:  # what it does not write again is an orphan
                    (root / p).unlink()
            code, out = run(root, g, g["run"])
            why = unproven(root, g, out) if code == 0 else None
            if why:
                code, out = 2, f"{out}\nregen: {why}"
        finally:  # also on a crash or Ctrl-C: --check never leaves the tree modified
            after = outputs(root, g)
            if a.check:
                restore(root, before, after)
            elif code != 0:  # put back what an authoritative run removed and did not write
                for p in set(before) - set(after):
                    (root / p).write_bytes(before[p])
            keep_times(root, before, times)
        diff = changes(before, after)
        took = f"{time.monotonic() - t0:.1f}s"
        if code != 0:
            print(f"regen: {name}: FAILED ({took}, `{' '.join(g['run'])}` exit {code}):\n{tail(out)}")
            failed.append(name)
            continue
        if not diff:
            print(f"regen: {name}: fresh ({took})")
            continue
        print(f"regen: {name}: {'STALE (what regenerating changes)' if a.check else 'rewrote'} ({took})")
        for p, s in diff:
            print(f"    {p} | {s}")
        if a.check:
            stale.append(name)
    if failed:
        print(f"regen: generator(s) failed: {', '.join(failed)}", file=sys.stderr)
        return 2
    if stale:
        print(f"regen: stale: {', '.join(stale)}. Never hand-edit or hand-merge a generated file: take main's side "
              "of a conflict and run tools/regen.sh (contracts: tools/contract/bump.py --redo), then commit.",
              file=sys.stderr)
        return 1
    print(f"regen: {len(chosen)} generator(s) {'fresh' if a.check else 'done'}")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except KeyboardInterrupt:
        print("regen: interrupted (in --check the tree was restored)", file=sys.stderr)
        sys.exit(130)
