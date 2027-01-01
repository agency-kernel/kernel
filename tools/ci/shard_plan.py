#!/usr/bin/env python3
"""Deal the merge run's tests to its shards by measured time (tools/ci/README.md "Tests in shards").

`--partition hash:i/n` deals each test by its name, so one shard can get several slow tests: on 1 Jan shard 10 of 14
hit its 20-minute limit in every attempt of merge run 53120595834 while others took 8 minutes. This planner reads the
tests of both archives (`nextest list --message-format json`), gives each the time tools/ci/test-times.txt has for it
(the median of the known ones when it has none, say a new test), and places them slowest first on the least loaded
shard. Every shard computes the same plan from the same inputs, so each test runs in exactly one shard.

  shard_plan.py filter --times F --shard I --of N --list ARCHIVE=LIST.json...   the -E filter of shard I, per archive
  shard_plan.py show --times F --of N --list ARCHIVE=LIST.json...               the planned seconds of every shard
  shard_plan.py times ARCHIVE < nextest-output                                  test-times.txt lines from a run's log

`filter` prints one line per archive, `ARCHIVE<TAB>FILTER`, with FILTER empty when the shard has none of its tests.
"""
from __future__ import annotations

import argparse
import json
import re
import statistics
import sys
from pathlib import Path

Key = tuple[str, str, str]  # archive, binary id, test name


def read_times(path: Path) -> dict[Key, float]:
    """`archive<TAB>binary id<TAB>test<TAB>seconds` per line; `#` starts a comment."""
    times: dict[Key, float] = {}
    for n, line in enumerate(path.read_text().splitlines(), 1):
        line = line.split("#", 1)[0].rstrip()
        if not line:
            continue
        parts = line.split("\t")
        if len(parts) != 4:
            raise SystemExit(f"{path}:{n}: want archive, binary id, test and seconds, tab-separated: {line!r}")
        times[(parts[0], parts[1], parts[2])] = float(parts[3])
    return times


def read_list(archive: str, path: Path) -> list[Key]:
    """The tests a default run of the archive runs: every test case that is not ignored."""
    doc = json.loads(path.read_text())
    out = []
    for suite in doc.get("rust-suites", {}).values():
        for name, case in suite.get("testcases", {}).items():
            if not case.get("ignored", False):
                out.append((archive, suite["binary-id"], name))
    return sorted(out)


def plan(tests: list[Key], times: dict[Key, float], n: int) -> list[list[Key]]:
    known = [times[t] for t in tests if t in times]
    default = statistics.median(known) if known else 1.0
    cost = {t: times.get(t, default) for t in tests}
    shards: list[list[Key]] = [[] for _ in range(n)]
    load = [0.0] * n
    for t in sorted(tests, key=lambda t: (-cost[t], t)):
        i = min(range(n), key=lambda i: (load[i], i))
        shards[i].append(t)
        load[i] += cost[t]
    return shards


def filter_of(tests: list[Key]) -> str:
    """A nextest filterset naming exactly these tests: per binary, its tests by exact name."""
    by_bin: dict[str, list[str]] = {}
    for _, b, name in tests:
        by_bin.setdefault(b, []).append(name)
    return " | ".join(f"(binary_id(={b}) & ({' | '.join(f'test(={t})' for t in sorted(ns))}))"
                      for b, ns in sorted(by_bin.items()))


def lists(args: argparse.Namespace) -> tuple[list[str], list[Key]]:
    archives, tests = [], []
    for spec in args.list:
        archive, _, path = spec.partition("=")
        archives.append(archive)
        tests += read_list(archive, Path(path))
    return archives, tests


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("filter", "show"):
        p = sub.add_parser(name)
        p.add_argument("--times", type=Path, required=True)
        p.add_argument("--of", type=int, required=True)
        p.add_argument("--list", action="append", required=True, help="ARCHIVE=nextest-list.json")
        if name == "filter":
            p.add_argument("--shard", type=int, required=True)
    p = sub.add_parser("times")
    p.add_argument("archive")
    args = ap.parse_args(argv)

    if args.cmd == "times":
        # nextest's status lines: `PASS [  12.036s] (  1/4) server::read_scopes a_test` (SLOW and FAIL lines too).
        line = re.compile(r"^\s*(?:PASS|FAIL|SIGSEGV|SIGABRT|TIMEOUT) \[\s*([0-9.]+)s\]\s+(?:\(\s*\d+/\d+\)\s+)?(\S+) (\S+)")
        for raw in sys.stdin:
            m = line.match(raw)
            if m:
                print(f"{args.archive}\t{m.group(2)}\t{m.group(3)}\t{float(m.group(1)):.1f}")
        return 0
    if args.of < 1 or (args.cmd == "filter" and not 1 <= args.shard <= args.of):
        raise SystemExit(f"shard {getattr(args, 'shard', '-')} of {args.of}: out of range")
    times = read_times(args.times)
    archives, tests = lists(args)
    shards = plan(tests, times, args.of)
    if args.cmd == "show":
        known = [times[t] for t in tests if t in times]
        default = statistics.median(known) if known else 1.0
        for i, s in enumerate(shards, 1):
            secs = sum(times.get(t, default) for t in s)
            print(f"shard {i:2}: {len(s):4} tests, {secs:7.1f} s planned")
        print(f"{len(tests)} tests, {len(tests) - sum(t in times for t in tests)} without a measured time "
              f"(counted at the median, {default:.1f} s)")
        return 0
    mine = shards[args.shard - 1]
    for a in archives:
        print(f"{a}\t{filter_of([t for t in mine if t[0] == a])}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
