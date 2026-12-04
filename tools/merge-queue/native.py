#!/usr/bin/env python3
"""GitHub's native merge queue, behind the switch MQ_NATIVE, next to the tag queue (README "Native queue").

  group --base SHA   a merge group's checks (check_<name>, the tag queue's required_checks); status `placeholders`
                     when HEAD has a NEXT_ migration or contract vnext file (only the tag queue numbers them)
  gate --event ...   the ruleset's one required check (`queue-gate`): green on a pull request; on a merge group,
                     green only when ready and every required check succeeded (the tag queue's `decide`)
  route --head SHA   `native`, or `tags` while MQ_NATIVE is not `true` or the head has a placeholder
"""
from __future__ import annotations

import argparse
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import queue as mq  # noqa: E402  (this directory's queue.py: config, required checks, decide)
import renumber  # noqa: E402


def checks() -> list[str]:
    return [c["name"] for c in mq.CFG["always_checks"] + mq.CFG["path_checks"]]


def placeholders(rev: str) -> list[str]:
    return renumber.placeholders(renumber.Tree(rev + "^{tree}"))


def cmd_group(a) -> None:
    head = mq.git("rev-parse", "HEAD").stdout.strip()
    left = placeholders(head)
    req = mq.required_checks(a.base, head, Path(a.root))
    res = {f"check_{c}": "true" if c in req else "false" for c in checks()}
    if left:
        res.update(status="placeholders", reason="numbered only by the tag queue (approve with a tag): "
                   + ", ".join(left[:5]))
    else:
        res.update(status="ready", reason="")
    mq.out(required=",".join(req), **res)
    print(f"[native] group {head[:12]} on {a.base[:12]}: {res['status']}; checks {','.join(req)} {res['reason']}")


def cmd_gate(a) -> int:
    if a.event != "merge_group":
        print("[native] gate: a pull request's own checks are advisory; the merge group run decides")
        return 0
    outcome, detail = mq.decide(a.status or "missing", [c for c in a.required.split(",") if c],
                                mq.parse_results(a.results))
    if outcome == "green" and not set(mq.always_checks()) <= set(a.required.split(",")):
        outcome, detail = "incomplete", "an always-check is not required: refusing"
    print(f"[native] gate: {outcome} {detail} {a.reason}".rstrip())
    return 0 if outcome == "green" else 1


def cmd_route(a) -> None:
    on = os.environ.get("MQ_NATIVE", "") == "true"
    left = placeholders(a.head) if on else []
    route = "native" if on and not left else "tags"
    why = ("switch off (MQ_NATIVE)" if not on else "placeholders: " + ", ".join(left[:5]) if left
           else "no placeholder")
    mq.out(route=route, why=why)
    print(f"{route}\t{why}")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("group")
    g.add_argument("--base", required=True)
    g.add_argument("--root", default=".")
    t = sub.add_parser("gate")
    t.add_argument("--event", required=True)
    for k in ("status", "required", "results", "reason"):
        t.add_argument(f"--{k}", default="")
    r = sub.add_parser("route")
    r.add_argument("--head", required=True)
    a = ap.parse_args(argv)
    try:
        if a.cmd == "group":
            cmd_group(a)
        elif a.cmd == "gate":
            return cmd_gate(a)
        else:
            cmd_route(a)
    except (mq.QueueError, renumber.Refused) as e:
        print(f"[native] {a.cmd}: {e}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
