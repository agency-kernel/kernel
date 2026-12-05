#!/usr/bin/env python3
"""Which packages a pull request's `cargo test` runs (tools/ci/README.md "Changed-crate tests").

Input: the `crates` output of tools/ci/changes.py, crate folder names or `all`. Output (GITHUB_OUTPUT when set, else
stdout), one line: `args=<cargo test package arguments>`:
- `all`, an unknown folder, or no answer from cargo: `--workspace` (every test, as before);
- else `-p <name>` for each changed crate, each crate that depends on one of them (any dependency kind, directly or
  not: its tests may break), and always `fitness` (the architecture checks read every crate).
- `--workspace` too when cargo resolves other dependency features for the narrowed packages than for the workspace
  (`features_differ`): the cache holds the workspace's build, so such a run would rebuild those dependencies and
  everything above them, which costs more than the tests it skips.
The queue's merge run never uses this: it runs every test of both builds in shards. So a narrowed pull request run
can only miss a test that the queue still runs before anything lands.

Usage: test_scope.py --crates "<dirs>|all" [--metadata FILE]   (FILE: `cargo metadata --no-deps` JSON, self-test)
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ALWAYS = ["fitness"]


def workspace(meta: dict) -> dict[str, dict]:
    """{crate folder name: {"name", "deps": set of folder names}} for the workspace members."""
    pkgs = {}
    for p in meta["packages"]:
        folder = Path(p["manifest_path"]).parent.name
        pkgs[folder] = p
    by_path = {str(Path(p["manifest_path"]).parent): f for f, p in pkgs.items()}
    out = {}
    for f, p in pkgs.items():
        deps = {by_path[d["path"]] for d in p["dependencies"] if d.get("path") in by_path}
        out[f] = {"name": p["name"], "deps": deps - {f}}
    return out


def scope(crates: str, ws: dict[str, dict]) -> str:
    want = crates.split()
    if not want or "all" in want or any(c not in ws for c in want):
        return "--workspace"
    picked, todo = set(want), list(want)
    while todo:
        c = todo.pop()
        for f, info in ws.items():
            if c in info["deps"] and f not in picked:
                picked.add(f)
                todo.append(f)
    names = sorted({ws[f]["name"] for f in picked} | {n for n in ALWAYS if n in {i["name"] for i in ws.values()}})
    return " ".join(f"-p {n}" for n in names)


def features(args: str) -> set[str]:
    """Every dependency with its resolved features, for `cargo test <args>` (normal, build and dev edges)."""
    p = subprocess.run(["cargo", "tree", *args.split(), "-e", "normal,build,dev", "-f", "{p}|{f}", "--prefix", "none"],
                       capture_output=True, text=True, check=True)
    return {line.removesuffix(" (*)") for line in p.stdout.splitlines() if line and " (/" not in line}


def features_differ(args: str) -> list[str]:
    """Dependencies whose features under `args` are not exactly as under `--workspace` (each one rebuilds)."""
    if args == "--workspace":
        return []
    return sorted(features(args) - features("--workspace"))


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--crates", required=True)
    ap.add_argument("--metadata")
    a = ap.parse_args(argv)
    try:
        if a.metadata:
            meta = json.loads(Path(a.metadata).read_text())
        else:
            p = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], capture_output=True,
                               text=True, check=True)
            meta = json.loads(p.stdout)
        args = scope(a.crates, workspace(meta))
        if not a.metadata and (diff := features_differ(args)):
            print(f"test_scope: {args} resolves other dependency features than --workspace ({', '.join(diff)}): "
                  f"running every test, a rebuild would cost more", file=sys.stderr)
            args = "--workspace"
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError) as e:
        print(f"test_scope: {e}: running every test", file=sys.stderr)
        args = "--workspace"
    print(f"test_scope: crates={a.crates!r} -> {args}", file=sys.stderr)
    line = f"args={args}\n"
    out = os.environ.get("GITHUB_OUTPUT")
    if out and not a.metadata:
        with open(out, "a", encoding="utf-8") as fh:
            fh.write(line)
    sys.stdout.write(line)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
