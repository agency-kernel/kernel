#!/usr/bin/env python3
"""The git ref that stands for kernel main, in any checkout: a kernel clone, or a lane clone whose remote is a
transport repository whose `main` mirrors kernel main.

    python3 tools/mainref.py            # prints the ref (e.g. origin/main); exit 1 with the fix when there is none
    python3 tools/mainref.py --fetch    # fetches main first, then prints the ref

Resolution, first match wins:
  1. KERNEL_MAIN_REF, as given (a remote-tracking ref like `transport/main`, or any commit-ish). It must resolve.
     With --fetch it must be `<remote>/<branch>` or `refs/remotes/<remote>/<branch>` of a remote of this clone, and
     is fetched first: a local branch or a sha is refused there, since it could be a stale main.
  2. `<remote>/main`, remote = KERNEL_MAIN_REMOTE, else origin, else the clone's only remote; if that ref exists
     (always, after --fetch; a failed fetch stops).
  3. The one `refs/remotes/<remote>/main` of the clone, when there is exactly one.
Never a guess between several remotes: with two candidates and none of 1-2, it stops and names them.

--fetch fetches with an explicit refspec (`+refs/heads/main:refs/remotes/<remote>/main`), so it also works in a
single-branch or shallow clone whose configured refspec does not cover main.
"""
from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class NoMainRef(Exception):
    pass


def _git(root: Path, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(["git", *args], cwd=root, capture_output=True, text=True)


def _exists(root: Path, ref: str) -> bool:
    return _git(root, "rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}").returncode == 0


def main_ref(root: Path = ROOT, fetch: bool = False, env: dict | None = None) -> str:
    env = os.environ if env is None else env
    given = env.get("KERNEL_MAIN_REF", "").strip()
    remotes = _git(root, "remote").stdout.split()
    if given:
        if fetch:  # a ref read after --fetch must be the fetched one: never a stale local ref, never a guess
            r, branch = _remote_branch(given, remotes)
            if not r:
                raise NoMainRef(f"KERNEL_MAIN_REF={given} cannot be fetched (not <remote>/<branch> or "
                                f"refs/remotes/<remote>/<branch> of a remote of this clone: {', '.join(remotes) or 'none'})")
            _fetch(root, r, branch)
        if not _exists(root, given):
            raise NoMainRef(f"KERNEL_MAIN_REF={given} does not resolve to a commit in this clone")
        return given
    remote = env.get("KERNEL_MAIN_REMOTE", "").strip()
    if not remote:
        # origin; in a clone without one (a lane clone whose remote was renamed), its only remote.
        remote = "origin" if "origin" in remotes or len(remotes) != 1 else remotes[0]
    if fetch:
        if remote not in remotes:
            raise NoMainRef(f"no remote {remote} to fetch main from (remotes: {', '.join(remotes) or 'none'}). "
                            "Fix: set KERNEL_MAIN_REMOTE or KERNEL_MAIN_REF (e.g. transport/main)")
        _fetch(root, remote, "main")
    if _exists(root, f"{remote}/main"):
        return f"{remote}/main"
    found = _git(root, "for-each-ref", "--format=%(refname:lstrip=2)", "refs/remotes/*/main").stdout.split()
    if len(found) == 1:
        return found[0]
    raise NoMainRef(
        f"no ref for kernel main: {remote}/main does not exist"
        + (f" and several remotes have a main ({', '.join(found)})" if found else "")
        + ". Fix: set KERNEL_MAIN_REF (e.g. transport/main) or KERNEL_MAIN_REMOTE, or fetch main: "
        f"git fetch {remote} +refs/heads/main:refs/remotes/{remote}/main")


def _remote_branch(ref: str, remotes: list[str]) -> tuple[str, str]:
    """(remote, branch) of `<remote>/<branch>` or `refs/remotes/<remote>/<branch>`; ("", "") for anything else."""
    rest = ref.removeprefix("refs/remotes/")
    r, _, branch = rest.partition("/")
    return (r, branch) if r in remotes and branch else ("", "")


def _fetch(root: Path, remote: str, branch: str) -> None:
    p = _git(root, "fetch", "-q", remote, f"+refs/heads/{branch}:refs/remotes/{remote}/{branch}")
    if p.returncode != 0:
        raise NoMainRef(f"git fetch {remote} {branch} failed: {p.stderr.strip()}")


if __name__ == "__main__":
    try:
        print(main_ref(fetch="--fetch" in sys.argv[1:]))
    except NoMainRef as e:
        print(f"mainref: {e}", file=sys.stderr)
        sys.exit(1)
