#!/usr/bin/env python3
"""What a CI run must build, from the files it changes (tools/ci/README.md).

The base is the first parent of HEAD when HEAD is the merge the run tests: a pull request's merge ref
(refs/pull/N/merge) or the merge queue's merge commit (--base given, it must be HEAD's first parent). The changed files
are then `git diff --name-only <base> HEAD`: exactly what the merge brings, whatever main gained since the branch was
cut. Any other run (a push, a dispatch, a schedule), a HEAD that is not a merge, or a failing git command means
"run everything": the gate only ever skips on a positive, complete answer.

Outputs (GITHUB_OUTPUT when set, else stdout), one `key=value` per line:
  rust=true|false      false only when every changed file is a document no check reads (DOCS_ONLY below)
  mutations=<ids>      comma-separated ids of tests/mutations.d/*.yaml entries (not `ci: false`) whose `file` changed;
                       every CI entry when the run has no trustworthy diff
  mutation_dirs=<dirs> their `dir` values that hold a package-lock.json (npm ci needed), space-separated
  files=<n>            number of changed files, or `all`

Usage: changes.py [--event NAME] [--base SHA] [--list tests/mutations.d] [--files-from FILE]
  --list: the mutation registry, a directory or one file (tools/mutations/registry.py).
  --files-from: read the changed files from FILE instead of git (self-test).
       changes.py --mutation-paths   print the `on.pull_request.paths` list of .github/workflows/mutations.yml
"""
from __future__ import annotations

import argparse
import fnmatch
import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "mutations"))
import registry  # noqa: E402

# CHANGES_ROOT: the repository to read (the self-test points it at a scratch repository).
ROOT = Path(os.environ.get("CHANGES_ROOT") or Path(__file__).resolve().parents[2])

# Documents no build, test or CI step reads. A path matches if it matches one pattern and no exception. Anything
# read by a test (the lesson and guard tables: crates/fitness/tests/mutations_cited.rs) is an exception. The leak check
# (leaks.yml) still scans every file on every run.
DOCS_ONLY = ["*.md", "docs/*.md", "docs/**/*.md", ".claude/**/*.md", ".claude/*.md"]
DOCS_READ_BY_CHECKS = ["docs/lessons.md", "docs/guards.md", "docs/lessons.d/*.md", "docs/lessons.d/**/*.md"]


def match(path: str, patterns: list[str]) -> bool:
    # fnmatch's `*` crosses `/`, so the root pattern `*.md` is checked as "no slash" explicitly.
    for p in patterns:
        if p == "*.md":
            if "/" not in path and path.endswith(".md"):
                return True
        elif fnmatch.fnmatchcase(path, p):
            return True
    return False


def docs_only(path: str) -> bool:
    return match(path, DOCS_ONLY) and not match(path, DOCS_READ_BY_CHECKS)


def git(*args: str) -> str:
    return subprocess.run(["git", "-C", str(ROOT), *args], check=True, capture_output=True, text=True).stdout


def changed_files(event: str, base: str) -> list[str] | None:
    """The merge's changed files, or None when they cannot be known for sure (then everything runs)."""
    if event not in ("pull_request", "merge_queue"):
        return None
    try:
        parents = git("rev-list", "--parents", "-n", "1", "HEAD").split()[1:]
        if len(parents) != 2:
            print(f"changes: HEAD has {len(parents)} parent(s), not a merge: running everything", file=sys.stderr)
            return None
        if base and parents[0] != git("rev-parse", base).strip():
            print(f"changes: --base {base} is not HEAD's first parent: running everything", file=sys.stderr)
            return None
        return [f for f in git("diff", "--name-only", "--no-renames", parents[0], "HEAD").splitlines() if f]
    except subprocess.CalledProcessError as e:
        print(f"changes: git failed ({e.stderr.strip()}): running everything", file=sys.stderr)
        return None


def mutation_paths(entries: list[dict]) -> list[str]:
    """The wall files of the CI entries: what a pull request must touch to start the mutations workflow."""
    return sorted({m["file"] for m in entries if m.get("ci", True) is not False})


def decide(files: list[str] | None, entries: list[dict]) -> dict[str, str]:
    ci_entries = [m for m in entries if m.get("ci", True) is not False]
    if files is None:
        rust, picked = True, ci_entries
    else:
        # An empty diff (a merge that brings nothing) is not proof of anything: build it like any change.
        rust = not files or not all(docs_only(f) for f in files)
        changed = set(files)
        picked = [m for m in ci_entries if m["file"] in changed]
    dirs = sorted({m.get("dir", ".") for m in picked if (ROOT / m.get("dir", ".") / "package-lock.json").is_file()})
    return {
        "rust": "true" if rust else "false",
        "mutations": ",".join(m["id"] for m in picked),
        "mutation_dirs": " ".join(dirs),
        "files": "all" if files is None else str(len(files)),
    }


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--event", default=os.environ.get("GITHUB_EVENT_NAME", ""))
    ap.add_argument("--base", default="")
    ap.add_argument("--list", default=str(ROOT / "tests/mutations.d"))
    ap.add_argument("--files-from")
    ap.add_argument("--mutation-paths", action="store_true")
    a = ap.parse_args(argv)
    entries = registry.load(Path(a.list))
    if a.mutation_paths:
        print("".join(f'      - "{f}"\n' for f in mutation_paths(entries)), end="")
        return 0
    if a.files_from:
        files = [f for f in Path(a.files_from).read_text().splitlines() if f]
    else:
        files = changed_files("merge_queue" if a.base else a.event, a.base)
    res = decide(files, entries)
    if files is not None:
        for f in files:
            print(f"changes: {'doc ' if docs_only(f) else 'code'} {f}", file=sys.stderr)
    lines = "".join(f"{k}={v}\n" for k, v in res.items())
    out = os.environ.get("GITHUB_OUTPUT")
    if out and not a.files_from:
        with open(out, "a", encoding="utf-8") as fh:
            fh.write(lines)
    sys.stdout.write(lines)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
