#!/usr/bin/env python3
"""Splits the mutation entries over the nightly's machines (scripts/mutate.sh --shard K/N, .github/workflows/nightly.yml).

One entry costs a rebuild from the crate its `file` is in, plus one run of its test; its baseline costs one run per
distinct command (scripts/mutate.sh runs each once). So entries are ordered by what they build (`group`), then by
command, and cut into N consecutive parts of about equal cost: a part keeps rebuilding the same few crates on a warm
target, and entries that share a command share its baseline. A new entry takes its group's cost, so the parts follow
the registry with nothing to edit.

Every selected entry is in exactly one part, whatever the costs say (tests/mutate-selftest/run.sh, tools/ci/selftest.py).

CLI: `shards.py N < entries` (JSON lines, as registry.py prints them) shows each part: entries, commands, minutes.
"""
from __future__ import annotations

import json
import re
import sys

# (group prefix, seconds to rebuild after a mutation, seconds to run the test) on a GitHub-hosted runner; the first
# match wins. Runs: job logs of the 29 Nov to 22 Dec nightlies (half of an entry's time there: they built and ran
# twice). Rebuilds: the same logs scaled by the incremental / full rebuild ratio measured on 22 Dec 2026, rounded up.
# `node compiler` and `playwright` come from a local run of every 12th and 6th entry (no night reached a browser one). Only the balance depends on them: correct them from the
# `time:` lines of a full night when the parts drift apart.
COST = [
    ("cargo kernel < packs", 12, 5),
    ("cargo kernel", 7, 3),
    ("cargo server < packs", 12, 6),
    ("cargo server", 8, 5),
    ("cargo", 6, 3),
    ("spike cargo", 10, 15),
    ("playwright", 15, 15),
    ("node compiler", 0, 35),
    ("node", 0, 8),
    ("script", 0, 38),
]


def group(m: dict) -> str:
    """What the entry builds: its test's crate and the tree its mutation is in."""
    run, top = m["run"], m["file"].split("/")
    if "cargo test" in run:
        if m.get("dir", ".") != ".":
            return f"spike cargo {m['dir']}"
        p = re.search(r" (?:-p|--package)[ =](\S+)", run)
        return f"cargo {p[1] if p else '*'} < {'/'.join(top[:2])}"
    if "playwright" in run:
        return "playwright"
    if re.search(r"\b(node|npm|npx)\b", run):
        return "node compiler" if "/compiler/" in m["file"] else "node"  # its tests compile every fixture document
    return "script"


def cost(m: dict) -> tuple[int, int]:
    g = group(m)
    return next((b, r) for prefix, b, r in COST if g.startswith(prefix))


def command(m: dict) -> tuple[str, str]:
    return m.get("dir", "."), m["run"]


def split(entries: list[dict], n: int) -> list[list[dict]]:
    """`n` consecutive parts of the entries in build order; a part is empty only when there are too few entries."""
    order = sorted(entries, key=lambda m: (group(m), command(m)))  # stable: registry order within a command
    seconds, seen = [], set()
    for m in order:
        build, run = cost(m)
        seconds.append(build + run + (0 if command(m) in seen else run))
        seen.add(command(m))
    total, done, parts = sum(seconds), 0, [[] for _ in range(n)]
    for m, s in zip(order, seconds):
        parts[min(n - 1, int((done + s / 2) * n / total))].append(m)  # the part its midpoint falls in
        done += s
    return parts


def main() -> int:
    entries = [json.loads(line) for line in sys.stdin if line.strip()]
    for k, part in enumerate(split(entries, int(sys.argv[1]))):
        cmds = {command(m): cost(m)[1] for m in part}
        minutes = (sum(sum(cost(m)) for m in part) + sum(cmds.values())) / 60
        groups = sorted({group(m) for m in part})
        print(f"{k:2} {len(part):4} entries {len(cmds):4} commands {minutes:4.0f} min  {groups[0] if groups else '-'} .. {groups[-1] if groups else '-'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
