#!/usr/bin/env python3
"""What to do after a failed merge-queue run (README "Fail-fast"): the plan the land loop carries out.

The queue fails fast: an approval whose checks fail ends the run, and a failed batch keeps every member's tag. The
queue heals itself: after a red batch, the next run (a tag push, the schedule) runs its two halves, and a red half is
halved again (queue.py select). This only makes that sooner and sends the red member back at once. It names the red member and
says how to go on:

- the newest log row is `batch-red`: a member whose own pull request checks failed is red. Send it back (delete
  its tag, tell its lane) and re-dispatch with it excluded; the rest batch again.
- `batch-red` and no member is red on its own: the members break each other, or CI itself is broken. With
  --ci-fault (the same test fails for unrelated branches) hold: dispatch nothing, keep every tag, fix CI first.
  Otherwise re-dispatch: the queue halves the batch until the red one runs alone and loses its tag.
- `red` (a single approval): the queue already deleted its tag; re-dispatch so the approvals that fail-fast cancelled
  are not left waiting for the schedule.
- anything else: nothing to do.

Usage: triage.py [--log FILE] [--remote NAME] [--status FILE] [--ci-fault] [--repo OWNER/NAME]
  --log: the queue log; default: fetched from --remote (default `kernel`, the repository the queue runs in:
         `git fetch <remote> <log_branch>`, then `git show FETCH_HEAD:<log_file>`)
  --status: JSON {tag or branch: {"state": "success" | "failure" | "pending", "sha": "<head the checks ran on>"}},
         each member's own pull request checks. A failure counts only when its sha is the approved head (the tag's
         short sha): a stale or older failed run sends no good branch back. A bare state string has no sha: unknown.
Prints one JSON plan: {"outcome", "members", "red", "delete": [tags], "dispatch": null | {inputs}, "why",
"commands": [shell lines]}. It changes nothing itself.
"""
from __future__ import annotations

import argparse
import json
import shlex
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import queue as mq  # noqa: E402  (this directory's queue.py: its config and tag parsing)


def last_row(log: str) -> tuple[str, str, str] | None:
    """(spec, outcome, detail) of the newest decision row of the log (rows are appended)."""
    for line in reversed(log.splitlines()):
        cells = [c.strip() for c in line.strip().strip("|").split(" | ")]
        if len(cells) >= 5 and cells[1].startswith("`") and cells[1].endswith("`"):
            return cells[1].strip("`"), cells[3], cells[4]
    return None


def member_state(tag: str, status: dict) -> str:
    """The state of the member's own checks on its approved head; "unknown" when they ran on another commit."""
    try:
        branch, short = mq.parse_tag(tag)
    except mq.QueueError:
        return "unknown"
    st = status.get(tag, status.get(branch))
    if not isinstance(st, dict) or not str(st.get("sha", "")).startswith(short):
        return "unknown"
    return st.get("state", "unknown")


def plan(log: str, status: dict, ci_fault: bool = False, repo: str = "OWNER/REPO", remote: str = "kernel") -> dict:
    row = last_row(log)
    res = {"outcome": row[1] if row else "", "members": [], "red": [], "delete": [], "dispatch": None, "why": ""}
    if row is None:
        res["why"] = "no decision row in the log"
    elif row[1] == "batch-red":
        members = mq.batch_tags(row[0])
        red = [t for t in members if member_state(t, status) == "failure"]
        res.update(members=members, red=red)
        if red:
            res["delete"] = red
            rest = [t for t in members if t not in red]
            res["dispatch"] = {"exclude": " ".join(red)} if rest else None
            res["why"] = f"red on its own: {', '.join(red)}; sent back, the rest re-dispatched"
        elif ci_fault:
            res["why"] = "no member is red on its own and CI is broken: hold, every tag kept, fix CI first"
        else:
            res["dispatch"] = {}
            res["why"] = "no member is red on its own: they break each other; the queue halves the batch"
    elif row[1] == "red":
        res["members"] = [row[0]]
        res["dispatch"] = {}
        res["why"] = "a single red approval (its tag is already deleted); the cancelled ones run again"
    else:
        res["why"] = f"newest outcome {row[1]!r}: nothing to do"
    cmds = [f"git push {shlex.quote(remote)} {shlex.quote(':refs/tags/' + t)}" for t in res["delete"]]
    if res["dispatch"] is not None:
        args = "".join(f" -f {shlex.quote(f'inputs[{k}]={v}')}" for k, v in res["dispatch"].items())
        cmds.append(f"gh api -X POST repos/{repo}/actions/workflows/merge-queue.yml/dispatches -f ref="
                    f"{mq.CFG['target']}{args}")
    res["commands"] = cmds
    return res


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--log")
    ap.add_argument("--remote", default="kernel")
    ap.add_argument("--status")
    ap.add_argument("--ci-fault", action="store_true")
    ap.add_argument("--repo", default="OWNER/REPO")
    a = ap.parse_args(argv)
    if a.log:
        log = Path(a.log).read_text()
    else:
        f = subprocess.run(["git", "fetch", "--quiet", a.remote, mq.CFG["log_branch"]], capture_output=True, text=True)
        g = f.returncode == 0 and subprocess.run(["git", "show", f"FETCH_HEAD:{mq.CFG['log_file']}"],
                                                 capture_output=True, text=True)
        if not g or g.returncode != 0:
            print(f"triage: cannot read {mq.CFG['log_branch']}:{mq.CFG['log_file']} from remote {a.remote!r}: "
                  f"{(f.stderr if f.returncode else g.stderr).strip()} (give --remote or --log)", file=sys.stderr)
            return 2
        log = g.stdout
    status = json.loads(Path(a.status).read_text()) if a.status else {}
    print(json.dumps(plan(log, status, a.ci_fault, a.repo, a.remote), indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
