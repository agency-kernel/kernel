#!/usr/bin/env python3
"""When the UI security suite runs (s4-checks.yml `security`), and the verdict that stands for it (x-pr-security-in-queue).

The suite (spikes/s4-ui/test/unit/security.test.ts, 13 jobs, about 160 runner minutes) runs on every merge-queue run,
every merge_group event and every push to main. On a pull request it runs only when the pull request changes the
suite itself (INPUTS: the file, the closure of its relative imports, its weights) or how CI runs it (this workflow, the
merge action). Every other change to what the suite tests (the compiler, the packs, the fixtures) is checked by the
merge queue, which runs every shard on the merge it lands: a pull request can no longer land without them, and the
pull request's own run no longer repeats them. `check` and `tenants` stay on every pull request.

needed() is fail-closed: anything but a pull request whose complete diff is known and touches no INPUTS runs the suite.
verdict() is the `security-verdict` job: a called workflow whose jobs were skipped still reports success to its caller,
so this job fails unless the suite passed, or was skipped by the gate on a pull request. The queue's s4 run therefore
never reads a skipped or cancelled suite as a pass. tools/ci/selftest.py "s4 security" checks both, and that INPUTS
holds the suite's whole import closure.

Usage: s4_security.py verdict   (env EVENT, MERGE_SHA, GATE, RESULT; exit 1 when the run must not count as a pass)
"""
from __future__ import annotations

import fnmatch
import os
import re
import sys
from pathlib import Path

SUITE = "spikes/s4-ui/test/unit/security.test.ts"
INPUTS = [
    ".github/workflows/s4-checks.yml",
    ".github/actions/merge-queue-merge/*",
    SUITE,
    "spikes/s4-ui/test/unit/security-weights.json",
    # the relative-import closure of SUITE (selftest: harness_files() must be a subset of INPUTS)
    "spikes/s4-ui/test/unit/helpers.ts",
    "spikes/s4-ui/test/unit/oracle.ts",
    "spikes/s4-ui/test/people-fixture.ts",
    "spikes/s4-ui/fixtures/directory/people.json",
]


def needed(files: list[str] | None, event: str) -> bool:
    """False only for a pull request whose changed files are known, not empty, and none of them an INPUT."""
    if event != "pull_request" or not files:
        return True
    return any(fnmatch.fnmatchcase(f, p) for f in files for p in INPUTS)


def verdict(event: str, merge_sha: str, gate: str, result: str) -> tuple[bool, str]:
    if result == "success":
        return True, "UI security suite passed"
    if result == "skipped" and event == "pull_request" and not merge_sha and gate == "false":
        return True, ("UI security suite skipped on this pull request: it changes nothing the suite or its CI reads; "
                      "the merge queue runs every shard on the merge it lands")
    return False, (f"UI security suite {result or 'absent'} (event {event or '?'}, gate {gate or '?'}"
                   f"{', merge queue' if merge_sha else ''}): only a pass counts")


IMPORT = re.compile(r"""(?:from|import)\s+['"](\.{1,2}/[^'"]+)['"]|new URL\(\s*['"](\.{1,2}/[^'"]+)['"]""")


def harness_files(root: Path) -> list[str]:
    """SUITE and every file it reaches through relative imports (and `new URL('./x', import.meta.url)` reads)."""
    root = root.resolve()
    seen, todo = set(), [root / SUITE]
    while todo:
        f = todo.pop()
        rel = f.relative_to(root).as_posix()
        if rel in seen or not f.is_file():
            continue
        seen.add(rel)
        if f.suffix in (".ts", ".tsx", ".js", ".mjs"):
            for m in IMPORT.finditer(f.read_text()):
                todo.append((f.parent / (m.group(1) or m.group(2))).resolve())
    return sorted(seen)


def main(argv: list[str]) -> int:
    if argv != ["verdict"]:
        print(__doc__.strip().splitlines()[-1], file=sys.stderr)
        return 2
    ok, why = verdict(os.environ.get("EVENT", ""), os.environ.get("MERGE_SHA", ""), os.environ.get("GATE", ""),
                      os.environ.get("RESULT", ""))
    print(why if ok else f"::error::{why}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
