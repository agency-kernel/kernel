"""Which of two landers may land now: a lease in git (README "Two landers, one at a time").

One ref of the kernel repository, `lease_ref`, points at an empty commit whose message is {"holder", "until", "good"}: whose
round it is, until when, and when the first lander last ended a round well. It is only ever moved from the value that was
read (`--force-with-lease`), so of two that take it at once git refuses one.
"""
from __future__ import annotations

import datetime as dt
import json

FORM = "%Y-%m-%dT%H:%M:%SZ"


def parse(text: str) -> dict | None:
    """The lease in a commit message; None for anything else, which then counts as no lease at all."""
    try:
        d = json.loads(text)
        time = lambda s: dt.datetime.strptime(s, FORM).replace(tzinfo=dt.timezone.utc)  # noqa: E731
        return {"holder": str(d["holder"]), "until": time(d["until"]), "good": time(d["good"]) if d["good"] else None}
    except (ValueError, KeyError, TypeError):
        return None


def may_take(lease: dict | None, me: str, silence: dt.timedelta, now: dt.datetime, rest: bool = False) -> bool:
    """Never while the other's round is under way. `silence`: how long the first lander must have ended no round well;
    zero for that lander itself, and not asked of a spare that lands only the `rest`, what the first one leaves to it."""
    if lease is None:
        return True
    if lease["holder"] != me and now < lease["until"]:
        return False
    return rest or lease["good"] is None or now - lease["good"] >= silence


class Lease:
    def __init__(self, git, kernel: str, ref: str, me: str, silence_minutes: int, minutes: int, identity: dict,
                 rest: bool = False, clock=lambda: dt.datetime.now(dt.timezone.utc)):
        self.git, self.kernel, self.ref, self.me = git, kernel, ref, me
        self.silence, self.length = dt.timedelta(minutes=silence_minutes), dt.timedelta(minutes=minutes)
        self.identity, self.rest, self.clock = identity, rest, clock

    def read(self) -> tuple[str, dict | None]:
        """(the ref's commit or "", the lease). A remote that cannot be read raises: it is never taken for free."""
        line = self.git.out("ls-remote", self.kernel, self.ref)
        if not line:
            return "", None
        old = line.split()[0]
        self.git.run("fetch", "--quiet", "--no-tags", self.kernel, self.ref)
        return old, parse(self.git.out("log", "-1", "--format=%B", old))

    def write(self, old: str, until: dt.datetime, good: dt.datetime | None) -> bool:
        text = json.dumps({"holder": self.me, "until": until.strftime(FORM), "good": good and good.strftime(FORM)})
        tree = self.git.run("mktree", input="").stdout.strip()
        commit = self.git.run("commit-tree", tree, input=text, env=self.identity).stdout.strip()
        p = self.git.run("push", "--quiet", "--no-verify", f"--force-with-lease={self.ref}:{old}", self.kernel,
                         f"{commit}:{self.ref}", check=False)
        return p.returncode == 0

    def take(self) -> bool:
        """Take it, or make our own last longer. False: the other lander has it."""
        old, lease = self.read()
        now = self.clock()
        good = lease["good"] if lease else None
        return may_take(lease, self.me, self.silence, now, self.rest) and self.write(old, now + self.length, good)

    def release(self, well: bool = True) -> None:
        """The round is over, `well` or by an error. Only a round of the first lander that ended well is a sign of it: one
        that fails every time must not keep the spare out. Another's lease is left alone."""
        old, lease = self.read()
        now = self.clock()
        if lease and lease["holder"] == self.me:
            self.write(old, now, now if well and not self.silence else lease["good"])
