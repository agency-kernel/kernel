"""Which lane branches are approved, in what order they land, and which are held: read from the coordination branches of
the transport repository, the same files the orchestrator's own landing loop reads (README "Where approvals come from").

Pure functions over text; git and the kernel are land.py's. Everything read here is private: land.py prints none of it
for a branch that is not ported (README "What the public log shows").
"""
from __future__ import annotations

import datetime as dt
import json
import re
from dataclasses import dataclass

UTC = dt.timezone.utc
TIME = re.compile(r"\b(\d{1,2}) (Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) (\d{2}):(\d{2})Z")
MONTHS = {m: i for i, m in enumerate("Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split(), 1)}
VERDICT = re.compile(r"(?m)^\W{0,3}VERDICT (\S+) ([0-9a-f]{7,40})\S*?: (APPROVE|CHANGES NEEDED)\b(.*)$")
# One line for several branches (`VERDICT a 1111111, b 2222222: APPROVE`), and a note before the colon.
MANY = re.compile(r"(?m)^VERDICT ((?:\S+ [0-9a-f]{7,40}(?:, and |, | and ))+\S+ [0-9a-f]{7,40}): (APPROVE|CHANGES NEEDED)(.*)$")
NOTED = re.compile(r"(?m)^VERDICT (\S+ [0-9a-f]{7,40}) (\([^()\n]*\)): (APPROVE|CHANGES NEEDED)(.*)$")
# A refusal counts wherever it stands on its line, for each branch it names: a missed approval waits, a missed refusal
# lands what a reviewer took back.
REFUSED = re.compile(r"\bVERDICT ((?:(?!: (?:APPROVE|CHANGES NEEDED)|\bVERDICT\b).)+): CHANGES NEEDED\b(.*)")
NAMED = re.compile(r"([^\s`*]+)[`*]* [`*]*([0-9a-f]{7,40})(?![0-9a-z])")
TIER = re.compile(r"\btier (\d+)\b", re.I)
# A lane's own word not to land its branch, and the clause that only names the branches it waits for.
HOLD = re.compile(r"(?i:\b(?:do not|don't|must not|never to)\s+(?:(?:review|port|merge)\s+or\s+)?(?:land|port|merge)\b)"
                  r"|^[\s*>-]*(?:HOLD|WAIT)\b(?! is lifted)")
WAITS_FOR = re.compile(r"(?i)\b(?:after|until|once)\b(?:(?!\b(?:do not|don't|must not|never)\b)[^,;:])*")
# What follows these words on a NEW line names other branches: replaced ones, or the one it is stacked on.
OTHERS = re.compile(r"(?i:\b(?:replac\w+|supersed\w+|stacked on|on top of|instead of)\b)")


@dataclass(frozen=True)
class Verdict:
    branch: str
    sha: str
    ok: bool
    at: dt.datetime
    reviewer: str
    tier: int | None
    lane: str | None = None
    aside: bool = False  # a refusal inside a sentence: said or quoted about that commit, not about a later head


def same(a: str, b: str) -> bool:
    """Two abbreviations of one commit."""
    n = min(len(a), len(b))
    return n >= 7 and a[:n] == b[:n]


def stem(branch: str) -> str:
    """x-26 replaces x-25: a hold, and an approval of the whole, covers both."""
    return re.sub(r"-\d+$", "", branch)


def post_time(header: str, now: dt.datetime) -> dt.datetime | None:
    """The time a post's heading states; the heading has no year."""
    m = TIME.search(header)
    if not m:
        return None
    try:
        t = dt.datetime(now.year, MONTHS[m[2]], int(m[1]), int(m[3]), int(m[4]), tzinfo=UTC)
        return t.replace(year=now.year - 1) if t > now + dt.timedelta(days=60) else t
    except ValueError:
        return None


def posts(text: str, now: dt.datetime) -> list[tuple[str, dt.datetime | None, str]]:
    """(heading, time, body), newest first as in the file. A heading in the future has the time of the post above it, or
    a mistyped date would keep an old verdict the newest."""
    text = NOTED.sub(r"VERDICT \1: \3 \2\4", text)
    text = MANY.sub(lambda m: "\n".join(f"VERDICT {x}: {m[2]}{m[3]}" for x in re.split(r", and |, | and ", m[1])), text)
    out: list[tuple[str, dt.datetime | None, str]] = []
    above = now
    for part in re.split(r"(?m)^(?=## )", text):
        if not part.startswith("## "):
            continue
        head, _, body = part.partition("\n")
        t = post_time(head, now)
        if t and t > now + dt.timedelta(minutes=10):
            t = above
        elif t:
            above = min(t, now)
        out.append((head, t, body))
    return out


class Inboxes:
    """The inbox files: {key: text}. Only a reviewer's inbox gives verdicts; a lane's copy of one counts for nothing."""

    def __init__(self, texts: dict[str, str], reviewers: str, now: dt.datetime):
        rx = re.compile(reviewers)
        self.now = now
        self.review = {k: posts(t, now) for k, t in texts.items() if rx.fullmatch(k)}
        self.lanes = {k: posts(t, now) for k, t in texts.items() if not rx.fullmatch(k)}

    def verdicts(self) -> list[Verdict]:
        out = []
        for key, ps in self.review.items():
            for _, t, body in ps:
                if not t:
                    continue
                told = [(m[1], m[2], True, m[4], False) for m in VERDICT.finditer(body) if m[3] == "APPROVE"]
                for m in REFUSED.finditer(body):
                    aside = bool(re.search(r"\w", body[body.rfind("\n", 0, m.start()) + 1:m.start()]))
                    told += [(br, sha, False, m[2], aside) for br, sha in NAMED.findall(re.sub(r"\([^()]*\)", "", m[1]))]
                for br, sha, ok, rest, aside in told:
                    tier = TIER.search(rest)
                    out.append(Verdict(br, sha, ok, t, key, int(tier[1]) if tier else None, self.lane_of(br), aside))
        return out

    def lane_of(self, branch: str) -> str | None:
        """The lane that owns a branch: its prefix when that is an inbox, else the one lane whose inbox has its verdict."""
        prefix = branch.split("/", 1)[0]
        if prefix in self.lanes:
            return prefix
        rx = re.compile(rf"VERDICT {re.escape(branch)} [0-9a-f]")
        told = [k for k, ps in self.lanes.items() if any(rx.search(b) for _, _, b in ps)]
        return told[0] if len(told) == 1 else None

    def approved(self, heads: dict[str, str]) -> dict[str, Verdict]:
        """The approval that stands for each branch: the newest verdict; when that is an APPROVE of an older commit, the
        approval of the branch's head itself, unless the branch was refused at or after it. Equal times: the refusal.
        A refusal inside a sentence counts when it names the head."""
        by: dict[str, list[Verdict]] = {}
        for v in self.verdicts():
            if v.aside and not same(heads.get(v.branch, ""), v.sha):
                continue
            by.setdefault(v.branch, []).append(v)
        out = {}
        for br, vs in by.items():
            v = max(vs, key=lambda v: (v.at, not v.ok))
            head = heads.get(br, "")
            if v.ok and not same(head, v.sha):
                at_head = [x for x in vs if x.ok and same(head, x.sha)]
                best = max(at_head, key=lambda x: x.at, default=None)
                if best and not any(not x.ok and x.at >= best.at for x in vs):
                    v = best
            if v.ok:
                out[br] = v
        return out

    def held_by_lane(self, approved: dict[str, Verdict]) -> set[str]:
        """Branches whose own lane asked not to land them, in a sentence that names the branch or its approved commit.
        Lifted by the lane's later NEW for that branch, or by a later approval of a commit the sentence does not name."""
        held = set()
        for br, v in approved.items():
            name = re.compile(r"(?<![\w/-])" + re.escape(br) + r"(?![\w/-])")
            # A heading with a number (## #12) is a post to the lane, not its own.
            own = [(t, b) for h, t, b in self.lanes.get(v.lane or "", []) if t and not re.match(r"##\s*#\d", h)]
            renewed = max((t for t, b in own if any(self.renews(ln, name) for ln in b.splitlines())), default=None)
            for t, b in own:
                if renewed and renewed >= t:
                    continue
                for s in re.split(r"(?<=[.;])\s+|\n\s*\n|\n(?=\s*[-*] )", b):
                    if HOLD.search(s) and (v.sha[:7] in s or (name.search(WAITS_FOR.sub(" ", s)) and v.at <= t)):
                        held.add(br)
        return held

    @staticmethod
    def renews(line: str, name: re.Pattern) -> bool:
        if not re.match(r"\W*NEW\b", line):
            return False
        cut = min((m.start() for m in (OTHERS.search(line), HOLD.search(line)) if m), default=len(line))
        return bool(name.search(line[:cut]))

    def title(self, branch: str, sha: str) -> str:
        """The `Title:` line of the lane's NEW block for this branch and commit."""
        for ps in self.lanes.values():
            for _, _, body in ps:
                for block in re.split(r"(?m)^(?=NEW)", body)[1:]:
                    first = block.split("\n", 1)[0]
                    if branch in first and sha[:7] in block:
                        m = re.search(r"(?m)^Title:\s*(.+?)\s*$", block)
                        if m:
                            return m[1][:120]
        return ""


def lines(text: str) -> list[list[str]]:
    return [f for f in (ln.split("#")[0].split() for ln in text.splitlines()) if f]


@dataclass
class Holds:
    """The orchestrator's files: the branches that go first, the ports it parked, the heads kept out of the queue."""
    priority: set[str]
    parked: list[tuple[str, str]]    # (branch, commit): not this commit; a new head is not held
    excluded: list[tuple[str, str]]  # (branch, commit or *): `*` holds every head and every number of the branch
    in_review: list[tuple[str, str]]

    @classmethod
    def read(cls, priority: str, parked: str, excluded: str, queue: str) -> "Holds":
        pair = lambda t: [(f[0], f[1]) for f in lines(t) if len(f) >= 2]  # noqa: E731
        return cls({f[0] for f in lines(priority)}, pair(parked), pair(excluded),
                   [(i["branch"], i["sha"]) for i in json.loads(queue)["items"]])

    def reason(self, v: Verdict) -> str:
        if any(sha == "*" and stem(b) == stem(v.branch) for b, sha in self.excluded):
            return "held by the orchestrator until its line is removed"
        if any(b == v.branch and same(sha, v.sha) for b, sha in self.parked):
            return "parked by the orchestrator at this commit"
        return ""


def unapproved_bases(verdicts: list[Verdict], approved: dict[str, Verdict], holds: Holds, landed: set[str]) -> list[tuple[str, str, bool]]:
    """(branch, commit, refused): heads that must not reach main inside another branch: in review, or refused."""
    cand = [(b, s, False) for b, s in holds.in_review] + sorted({(v.branch, v.sha, True) for v in verdicts if not v.ok})
    return [c for c in cand if c[0] not in landed and not any(c[0] == b and same(c[1], s) for b, s in holds.parked)
            and not (c[0] in approved and same(approved[c[0]].sha, c[1]))]


def stacked_on(v: Verdict, commits: list[str], bases: list[tuple[str, str, bool]], verdicts: list[Verdict]) -> str:
    """The unapproved branch this approved one contains, or "". `commits`: the branch's own, newest first. A refused
    commit is settled when a later commit of the same base, also inside, was approved: lanes fix by adding a commit."""
    at = lambda sha: next((i for i, c in enumerate(commits) if same(c, sha)), None)  # noqa: E731
    for base, sha, refused in bases:
        i = at(sha) if stem(base) != stem(v.branch) else None
        if i is None:
            continue
        fixed = [at(x.sha) for x in verdicts if x.ok and x.branch == base] if refused else []
        if not any(g is not None and g < i for g in fixed):
            return base
    return ""


def order(approved: dict[str, Verdict], holds: Holds) -> list[Verdict]:
    """Landing blockers first, then the oldest approval."""
    return sorted(approved.values(), key=lambda v: (v.branch not in holds.priority, v.at, v.branch))
