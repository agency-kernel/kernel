#!/usr/bin/env python3
"""Drop the workspace's own crates from a cargo target dir before it is cached (.github/actions/rust-cache).

Keeps dependency builds (deps/, build/, .fingerprint/ entries of crates.io and git crates); removes every artifact of
a workspace member (package or target name, `-` or `_`), incremental dirs and top-level binaries. Usage: prune.py WS
"""
from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path


def member_names(ws: Path) -> set[str]:
    meta = json.loads(subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"],
                                     cwd=ws, check=True, capture_output=True, text=True).stdout)
    names = set()
    for p in meta["packages"]:
        names.add(p["name"])
        names.update(t["name"] for t in p["targets"])
    return names | {n.replace("-", "_") for n in names}


def prune(target: Path, names: set[str]) -> tuple[int, int]:
    # `<name>-<16 hex>` optionally prefixed by lib and followed by an extension: exact names only, so a dependency
    # whose name merely starts with a member's name is kept.
    own = re.compile(r"^(?:lib)?(?:" + "|".join(sorted(map(re.escape, names), key=len, reverse=True)) +
                     r")-[0-9a-f]{16}(?:\..*)?$")
    removed = kept = 0
    for profile in [d for d in target.iterdir() if d.is_dir()]:
        shutil.rmtree(profile / "incremental", ignore_errors=True)
        for sub in ("deps", "build", ".fingerprint"):
            d = profile / sub
            if not d.is_dir():
                continue
            for e in d.iterdir():
                # The layout of cargo 1.100 (rust-toolchain.toml): build/<package>/<hash>/, one directory per package
                # holding its whole build (rev6 #810, 1 Jan). The name alone is the package: exact, as above.
                if own.match(e.name) or (sub == "build" and e.is_dir() and e.name in names):
                    shutil.rmtree(e) if e.is_dir() and not e.is_symlink() else e.unlink()
                    removed += 1
                else:
                    kept += 1
        for e in profile.iterdir():  # top-level binaries, .d files and examples of the workspace
            if e.is_file() or e.is_symlink():
                e.unlink()
        shutil.rmtree(profile / "examples", ignore_errors=True)
    return removed, kept


def main() -> int:
    ws = Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()
    target = ws / "target"
    if not target.is_dir():
        print(f"prune: no {target}, nothing to cache-prune")
        return 0
    removed, kept = prune(target, member_names(ws))
    print(f"prune: removed {removed} workspace artifacts, kept {kept} dependency artifacts in {target}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
