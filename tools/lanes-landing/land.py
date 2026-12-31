#!/usr/bin/env python3
"""Lanes landing (tools/lanes-landing/README.md): ports reviewed lane branches to kernel pull requests and approves
them for the kernel merge queue, with no orchestrator turn.

A lane pushes its branch to the transport repository and posts it for review; a reviewer lane answers in its inbox
(`VERDICT <branch> <sha>: APPROVE (tier N, ...)`, transport branch `inbox_ref`). For each approved branch, landing
blockers first, then the oldest approval, `run` checks the gates and, when every one passes, builds ONE commit on
kernel main (the tree of main merged with the branch, author and committer the kernel bot), pushes it as <branch> to
the kernel repository and opens the pull request. A later run, once that pull request's own checks are green, pushes the
kernel approval tag approved/<branch>/<ported sha12>; the merge queue then tests and lands it as any other approval. Nothing
is pushed unless --live is given AND the environment says LANES_LANDING=on (the kill switch, a repository variable in the workflow).

Outcomes, one per approved branch (the next run decides again):
  ported         pushed branch and pull request                               (would-port without --live)
  approved       its pull request is green: pushed the kernel approval tag    (would-approve without --live)
  checks, red    the pull request's checks still run / one failed
  already        its approval tag is on the kernel; the queue has it
  returned       the queue refused this very commit: it waits for a new approval
  closed         someone closed its pull request without merging: it waits for a new approval
  landed, merged the queue merged this branch, or main already contains its changes
  old            the approval is older than max_age_hours
  full           max_open pull requests use the runners (a landing blocker does not wait); retried next run
  held           the lane asked not to land it, or the orchestrator holds, parks or excludes it
  stacked        it contains a branch that is in review or refused
  foreign        a kernel branch of that name exists and the bot never wrote it
  invalid, stale, no-lane, self-review, tier
  conflict       the branch does not merge cleanly into kernel main
  protected      the change touches a protected path (config.toml `protected`): the orchestrator lands it
  leak           the leak check refuses the ported commit (text, message or branch name)
The log of a public workflow names only branches that are ported or would be; the others are counts. --details FILE
writes every branch with its reason, for a run on a machine of ours.
Tokens arrive in the environment (LANDING_TRANSPORT_TOKEN, LANDING_KERNEL_TOKEN), never on a command line.
"""
from __future__ import annotations

import argparse
import base64
import datetime as dt
import json
import os
import re
import subprocess
import sys
import tomllib
import traceback
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "leak-check"))
sys.path.insert(0, str(HERE))
import check as leak_check  # noqa: E402
import inbox  # noqa: E402
import lease  # noqa: E402


class LandingError(Exception):
    pass


def load_config(path: Path | None = None) -> dict:
    return tomllib.loads((path or Path(os.environ.get("LANDING_CONFIG", HERE / "config.toml"))).read_text())


# ---- git ---------------------------------------------------------------------------------------------------------

def auth_env(urls_tokens: list[tuple[str, str]]) -> dict:
    """git config entries through the environment: an Authorization header per repository URL, so a token never
    appears in argv, in a URL or in a config file."""
    env = dict(os.environ)
    pairs = [(f"http.{u}.extraheader",
              "AUTHORIZATION: basic " + base64.b64encode(f"x-access-token:{t}".encode()).decode())
             for u, t in urls_tokens if t and u.startswith("https://")]
    pairs.append(("advice.detachedHead", "false"))
    env["GIT_CONFIG_COUNT"] = str(len(pairs))
    for i, (k, v) in enumerate(pairs):
        env[f"GIT_CONFIG_KEY_{i}"], env[f"GIT_CONFIG_VALUE_{i}"] = k, v
    env["GIT_TERMINAL_PROMPT"] = "0"
    return env


class Git:
    def __init__(self, repo: Path, env: dict):
        self.repo, self.env = repo, env

    def run(self, *args: str, check: bool = True, input: str | None = None,
            env: dict | None = None) -> subprocess.CompletedProcess:
        p = subprocess.run(["git", "-C", str(self.repo), *args], capture_output=True, text=True,
                           env={**self.env, **(env or {})}, input=input)
        if check and p.returncode != 0:
            raise LandingError(f"git {args[0]} failed: {p.stderr.strip()[:500]}")
        return p

    def out(self, *args: str, check: bool = True) -> str:
        return self.run(*args, check=check).stdout.strip()

    def ref(self, name: str) -> str | None:
        p = self.run("rev-parse", "--verify", "--quiet", f"{name}^{{commit}}", check=False)
        return p.stdout.strip() or None


# ---- rules -------------------------------------------------------------------------------------------------------

def glob_rx(pattern: str) -> re.Pattern:
    out, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**", i):
            out += ".*"
            i += 2
        elif pattern[i] == "*":
            out += "[^/]*"
            i += 1
        elif pattern[i] == "?":
            out += "[^/]"
            i += 1
        else:
            out += re.escape(pattern[i])
            i += 1
    return re.compile(rf"\A{out}\Z")


def matches(path: str, patterns: list[str]) -> bool:
    return any(glob_rx(p).match(path) for p in patterns)


def valid_branch(git: Git, branch: str, cfg: dict) -> bool:
    return (bool(branch) and branch != cfg["target"] and re.fullmatch(r"[A-Za-z0-9._/-]+", branch) is not None
            and ".." not in branch and git.run("check-ref-format", f"refs/heads/{branch}", check=False).returncode == 0)


@dataclass
class Result:
    branch: str
    outcome: str
    reason: str = ""
    kernel_sha: str = ""
    extra: dict = field(default_factory=dict)

    def row(self) -> str:
        return f"| `{self.branch}` | {self.outcome} | {self.extra.get('title', '')} | {self.kernel_sha[:12]} |"


# ---- the run -----------------------------------------------------------------------------------------------------

T, K = "refs/lanes-landing/transport", "refs/lanes-landing/kernel"


def bot_env(cfg: dict) -> dict:
    return {f"GIT_{who}_{k}": cfg[f"bot_{k.lower()}"] for who in ("AUTHOR", "COMMITTER") for k in ("NAME", "EMAIL")}


def lease_for(git: Git, cfg: dict, kernel: str, holder: str, rest: bool = False) -> lease.Lease:
    silence = 0 if holder == cfg["first_lander"] else cfg["spare_after_minutes"]
    return lease.Lease(git, kernel, cfg["lease_ref"], holder, silence, cfg["lease_minutes"], bot_env(cfg), rest)


class Landing:
    def __init__(self, git: Git, cfg: dict, transport: str, kernel: str, live: bool, api=None,
                 now: dt.datetime | None = None, turn: lease.Lease | None = None):
        self.git, self.cfg, self.transport, self.kernel, self.live, self.api = git, cfg, transport, kernel, live, api
        self.now = now or dt.datetime.now(dt.timezone.utc)
        self.turn, self.waited = turn, False  # the lease a live run lands under; a dry run needs none
        self.results: list[Result] = []
        self.prs: dict[str, dict] = {}
        self.checks: dict[str, str] = {}

    def fetch(self) -> None:
        p = self.cfg["tag_prefix"]
        self.git.run("fetch", "--quiet", "--no-tags", "--prune", "--force", self.transport,
                     f"+refs/heads/*:{T}/heads/*")
        self.git.run("fetch", "--quiet", "--no-tags", "--prune", "--force", self.kernel,
                     f"+refs/heads/*:{K}/heads/*", f"+refs/tags/{p}*:{K}/tags/{p}*")

    def file(self, ref: str, path: str) -> str:
        """A coordination file of transport. A missing one stops the run: without its holds nothing may land."""
        return self.git.out("show", f"{T}/heads/{ref}:{path}")

    def read(self) -> None:
        cfg, git = self.cfg, self.git
        paths = git.out("ls-tree", "--name-only", f"{T}/heads/{cfg['inbox_ref']}", "inbox/").splitlines()
        texts = {Path(p).stem: self.file(cfg["inbox_ref"], p) for p in paths if p.endswith(".md")}
        self.box = inbox.Inboxes(texts, cfg["reviewers"], self.now)
        self.holds = inbox.Holds.read(*(self.file(cfg["holds_ref"], cfg[k]) for k in
                                        ("priority_file", "parked_file", "excluded_file", "review_queue_file")))
        heads = dict(ln.split("\t") for ln in git.out(
            "for-each-ref", "--format=%(refname:lstrip=4)%09%(objectname)", f"{T}/heads/").splitlines())
        log = git.out("log", "--first-parent", "--format=%B", f"{K}/heads/{cfg['target']}")
        self.landed = set(re.findall(r"(?m)^Merge (\S+) \([0-9a-f]+\) via merge queue$", log))
        self.verdicts = self.box.verdicts()
        self.approved = self.box.approved(heads)
        self.told = self.box.held_by_lane(self.approved)
        self.bases = inbox.unapproved_bases(self.verdicts, self.approved, self.holds, self.landed)

    def read_kernel(self) -> None:
        """The open pull requests with the state of their checks, and the approvals the queue sent back."""
        if self.api:
            self.prs = {p["branch"]: p for p in self.api.open_prs()}
            self.checks = {b: "draft" if p["draft"] else self.api.checks(p["sha"]) for b, p in self.prs.items()}
        log = self.git.run("show", f"{K}/heads/{self.cfg['queue_log_ref']}:{self.cfg['queue_log_file']}", check=False)
        rows = [[c.strip() for c in ln.strip().strip("|").split(" | ")] for ln in log.stdout.splitlines()]
        self.returned = {c[1].strip("`") for c in rows if len(c) >= 4 and c[3] in ("red", "conflict", "unnumbered")}

    def slots(self) -> int:
        """Pull requests that use runners. A red one, and one that conflicts with main, wait for their lane; of the green
        ones, which only wait for the queue, green_free take no place, and a draft neither. A commit pushed after this
        run's fetch is not known here: git cannot say that it conflicts, so it takes a place."""
        main = f"{K}/heads/{self.cfg['target']}"
        busy = [b for b, p in self.prs.items() if self.checks[b] == "pending" and
                (not self.git.ref(p["sha"]) or
                 self.git.run("merge-tree", "--write-tree", main, p["sha"], check=False).returncode == 0)]
        green = sum(1 for b in self.prs if self.checks[b] == "green")
        return len(busy) + max(0, green - self.cfg["green_free"])

    def decide(self, v: inbox.Verdict) -> Result:
        cfg, git, branch = self.cfg, self.git, v.branch
        r = Result(branch, "")
        if not valid_branch(git, branch, cfg):
            r.outcome, r.reason = "invalid", "not a branch name the landing accepts"
            return r
        if branch in self.landed:
            r.outcome, r.reason = "landed", "the merge queue merged it"
            return r
        if self.now - v.at > dt.timedelta(hours=cfg["max_age_hours"]):
            r.outcome, r.reason = "old", f"approved more than {cfg['max_age_hours']} hours ago"
            return r
        sha = git.ref(f"{T}/heads/{branch}")
        if not sha or not inbox.same(sha, v.sha):
            r.outcome, r.reason = "stale", "the branch head is not the approved commit"
            return r
        if v.reviewer == branch.split("/", 1)[0]:
            r.outcome, r.reason = "self-review", f"{v.reviewer} approved its own branch"
            return r
        if v.lane is None:
            r.outcome, r.reason = "no-lane", "no lane's inbox owns this branch"
            return r
        why = "the lane asked not to land it" if branch in self.told else self.holds.reason(v)
        if why:
            r.outcome, r.reason = "held", why
            return r
        main = git.ref(f"{K}/heads/{cfg['target']}")
        if not main:
            raise LandingError(f"kernel has no {cfg['target']}")
        base = inbox.stacked_on(v, git.out("rev-list", "--topo-order", f"{main}..{sha}").splitlines(), self.bases,
                                self.verdicts)
        if base:
            r.outcome, r.reason = "stacked", f"it contains {base}, which is not approved"
            return r
        if v.tier not in cfg["tiers"]:
            r.outcome, r.reason = "tier", f"tier {v.tier} does not land without the orchestrator"
            return r
        merged = git.run("merge-tree", "--write-tree", "--no-messages", main, sha, check=False)
        if merged.returncode != 0:
            r.outcome, r.reason = "conflict", "the branch does not merge cleanly into kernel main"
            return r
        tree = merged.stdout.split()[0]
        if tree == git.out("rev-parse", f"{main}^{{tree}}"):
            r.outcome, r.reason = "merged", "kernel main already has these changes"
            return r
        changed = git.out("diff", "--name-only", "--no-renames", main, tree).splitlines()
        bad = [p for p in changed if matches(p, cfg["protected"])]
        if bad:
            r.outcome, r.reason = "protected", f"changes {', '.join(bad[:5])}: the orchestrator lands it"
            return r
        if self.checks.get(branch) == "draft":
            r.outcome, r.reason = "draft", "its pull request is a draft: someone holds it"
            return r
        old = git.ref(f"{K}/heads/{branch}")
        if old and self.port_of(old, sha):
            r.kernel_sha = old
            r.extra = {"reviewer": v.reviewer, "tier": v.tier, "title": git.out("log", "-1", "--format=%s", old)}
            r.outcome, r.reason = self.ported_state(branch, old)
            if r.outcome:
                return r
        if self.api and branch not in self.prs and self.api.closed(branch, sha):
            r.outcome, r.reason = "closed", "its pull request was closed without merging"
            return r
        if old and git.out("log", "-1", "--format=%ae", old) != cfg["bot_email"]:
            r.outcome, r.reason = "foreign", "a kernel branch of that name exists that the bot did not write"
            return r
        if branch not in self.prs and self.taken >= cfg["max_open"] and branch not in self.holds.priority:
            r.outcome, r.reason = "full", f"{self.taken} pull requests use the runners; retried next run"
            return r
        message = self.message(main, sha, self.box.title(branch, sha), branch)
        commit = self.commit(tree, main, message)
        hits = self.leaks(main, commit, f"{message}{branch}\n")
        if hits:
            r.outcome, r.reason = "leak", f"the leak check refuses {hits}"
            return r
        r.kernel_sha = commit
        r.extra = {"reviewer": v.reviewer, "tier": v.tier, "title": message.splitlines()[0], "old": old or "", "sha": sha}
        r.outcome, r.reason = ("ported", "") if self.live else ("would-port", "the switch is off (dry run)")
        return r

    def tag(self, branch: str, sha: str) -> str:
        return f"{self.cfg['tag_prefix']}{branch}/{sha[:self.cfg['short_sha_len']]}"

    def ported_state(self, branch: str, port: str) -> tuple[str, str]:
        """What is next for a port that is on the kernel already. "": its pull request was never opened."""
        tag = self.tag(branch, port)
        if self.git.ref(f"{K}/tags/{tag}"):
            return "already", "the queue has its approval"
        if tag in self.returned:
            return "returned", "the queue refused this commit"
        if any(b == branch and inbox.same(sha, port) for b, sha in self.holds.excluded):
            return "held", "the orchestrator keeps this commit out of the queue"
        if branch not in self.prs:
            return "", ""
        state = self.checks[branch] if self.prs[branch]["sha"] == port else "pending"
        if state != "green":
            return ("red", "a check of its pull request failed") if state == "red" else ("checks", "its checks still run")
        return "approved" if self.live else "would-approve", "its pull request is green"

    def port_of(self, old: str, sha: str) -> bool:
        """The kernel branch is this commit's port, whoever made it: the bot's one commit whose tree is its parent
        merged with the approved commit."""
        if self.git.out("log", "-1", "--format=%ae %P", old).split()[0] != self.cfg["bot_email"]:
            return False
        parents = self.git.out("log", "-1", "--format=%P", old).split()
        if len(parents) != 1:
            return False
        p = self.git.run("merge-tree", "--write-tree", "--no-messages", parents[0], sha, check=False)
        return p.returncode == 0 and p.stdout.split()[0] == self.git.out("rev-parse", f"{old}^{{tree}}")

    def message(self, main: str, sha: str, title: str, branch: str) -> str:
        log = self.git.out("log", "--topo-order", "--no-merges", "--format=%H", f"{main}..{sha}").splitlines()
        title = title or (self.git.out("log", "-1", "--format=%s", log[0])[:120] if log else "") or branch
        co: list[str] = []
        for c in log:
            for line in self.git.out("log", "-1", "--format=%B", c).splitlines():
                if line.startswith("Co-Authored-By:") and line not in co:
                    co.append(line)
        return "\n".join([title, "", *co]).rstrip() + "\n"

    def commit(self, tree: str, parent: str, message: str) -> str:
        env = dict(self.git.env)
        for who in ("AUTHOR", "COMMITTER"):
            env[f"GIT_{who}_NAME"], env[f"GIT_{who}_EMAIL"] = self.cfg["bot_name"], self.cfg["bot_email"]
        p = subprocess.run(["git", "-C", str(self.git.repo), "commit-tree", tree, "-p", parent],
                           input=message, capture_output=True, text=True, env=env)
        if p.returncode != 0:
            raise LandingError(f"commit-tree failed: {p.stderr.strip()}")
        return p.stdout.strip()

    def leaks(self, main: str, commit: str, message: str) -> str:
        hashes = leak_check.load_hashes()
        hits = [f"message line {i}" for i, line in enumerate(message.splitlines(), 1)
                if leak_check.scan_line(line, hashes)]
        cwd = os.getcwd()
        try:
            os.chdir(self.git.repo)
            for path, no, text in leak_check.added_lines([f"{main}..{commit}"]):
                if not leak_check.skip(path) and leak_check.scan_line(text, hashes):
                    hits.append(f"{path}:{no}")
        finally:
            os.chdir(cwd)
        return ", ".join(hits[:5])

    def push(self, r: Result) -> None:
        lease = f"--force-with-lease=refs/heads/{r.branch}:{r.extra['old']}"
        self.git.run("push", "--quiet", "--no-verify", lease, self.kernel, f"{r.kernel_sha}:refs/heads/{r.branch}")
        self.api.open_pr(r.branch, self.cfg["target"], r.extra["title"],
                         f"Ported from lane head {r.extra['sha']}. Tier {r.extra['tier']}, approved by an "
                         "independent review. Ported by tools/lanes-landing; it lands through the merge queue.")

    def approve(self, r: Result) -> None:
        git, tag = self.git, self.tag(r.branch, r.kernel_sha)
        msg = f"reviewer: {r.extra['reviewer']}\ntier: {r.extra['tier']}\nverdict: APPROVE\nported by lanes landing\n"
        git.run("tag", "-a", "-f", "-F", "-", f"lanes-landing/{tag}", r.kernel_sha, input=msg, env=bot_env(self.cfg))
        git.run("push", "--quiet", "--no-verify", self.kernel, f"refs/tags/lanes-landing/{tag}:refs/tags/{tag}")
        git.run("tag", "-d", f"lanes-landing/{tag}")
        r.extra["kernel_tag"] = tag

    def run(self) -> list[Result]:
        if self.turn and not self.turn.take():
            self.waited = True
            return self.results
        well = False
        try:
            self.land()
            well = True
        finally:
            if self.turn:
                self.turn.release(well)
        return self.results

    def land(self) -> list[Result]:
        self.fetch()
        self.read()
        self.read_kernel()
        self.taken = self.slots()
        for v in inbox.order(self.approved, self.holds):
            r = self.decide(v)
            if r.outcome in ("ported", "approved"):
                if self.turn and not self.turn.take():  # longer than the lease: the other lander is at work
                    self.waited = True
                    break
                (self.push if r.outcome == "ported" else self.approve)(r)
            if r.outcome in ("ported", "would-port") and r.branch not in self.prs:
                self.taken += 1
            self.results.append(r)
        return self.results


class Api:
    """The kernel repository's pull requests (REST, the kernel token)."""

    def __init__(self, repo: str, token: str, base: str = "https://api.github.com"):
        self.repo, self.token, self.base = repo, token, base

    def call(self, method: str, path: str, body: dict | None = None):
        req = urllib.request.Request(f"{self.base}/repos/{self.repo}{path}", method=method,
                                     data=json.dumps(body).encode() if body is not None else None,
                                     headers={"Accept": "application/vnd.github+json",
                                              **({"Authorization": f"Bearer {self.token}"} if self.token else {})})
        with urllib.request.urlopen(req, timeout=30) as resp:
            return json.load(resp)

    def pages(self, path: str, key: str = "") -> list:
        out, n = [], 1
        while True:
            got = self.call("GET", f"{path}&per_page=100&page={n}")
            got = got[key] if key else got
            out += got
            if len(got) < 100:
                return out
            n += 1

    def pulls(self, query: str) -> list[dict]:
        """Of this repository's own branches: a fork's branch can have any name."""
        return [p for p in self.pages(f"/pulls?{query}")
                if (p["head"].get("repo") or {}).get("full_name", "").lower() == self.repo.lower()]

    def open_prs(self) -> list[dict]:
        """Every open one, drafts too: whether a branch has a pull request is asked here only."""
        return [{"branch": p["head"]["ref"], "sha": p["head"]["sha"], "number": p["number"], "draft": bool(p.get("draft"))}
                for p in sorted(self.pulls("state=open"), key=lambda p: p["number"])]

    def closed(self, branch: str, sha: str) -> bool:
        """The pull request of this very lane commit was closed by hand."""
        head = f"{self.repo.split('/')[0]}:{urllib.parse.quote(branch, safe='')}"
        return any(not p.get("merged_at") and f"Ported from lane head {sha}" in (p.get("body") or "")
                   for p in self.pulls(f"state=closed&head={head}"))

    def checks(self, sha: str) -> str:
        """green, red or pending. No check at all is pending: the runs of a new pull request take a moment to appear."""
        runs = self.pages(f"/commits/{sha}/check-runs?filter=latest", "check_runs")
        if any(c["status"] == "completed" and c["conclusion"] not in GREEN for c in runs):
            return "red"
        return "green" if runs and all(c["status"] == "completed" for c in runs) else "pending"

    def open_pr(self, branch: str, base: str, title: str, body: str) -> None:
        found = [p for p in self.open_prs() if p["branch"] == branch]
        if found:  # the body names the lane commit the branch now holds
            self.call("PATCH", f"/pulls/{found[0]['number']}", {"title": title, "body": body})
        else:
            self.call("POST", "/pulls", {"head": branch, "base": base, "title": title, "body": body})


GREEN = ("success", "skipped", "neutral")
# Their branch and title are on the kernel pull request, or will be.
PUBLIC = ("ported", "would-port", "approved", "would-approve")


def report(results: list[Result]) -> list[str]:
    """What the log of a public workflow may show: the ported branches by name, every other one only in a count."""
    shown = [r for r in results if r.outcome in PUBLIC]
    counts: dict[str, int] = {}
    for r in results:
        if r not in shown:
            counts[r.outcome] = counts.get(r.outcome, 0) + 1
    out = ["| branch | outcome | title | kernel commit |", "|---|---|---|---|", *[r.row() for r in shown]] if shown else []
    return [*out, "", "Not ported: " + (", ".join(f"{n} {o}" for o, n in sorted(counts.items())) or "none")]


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("command", choices=["run", "take", "release"],
                    help="run: one landing round; take / release: the lease alone, for the other lander (exit 3: not yours)")
    ap.add_argument("--transport", default="", help="transport repository URL (or a local path in tests)")
    ap.add_argument("--kernel", required=True, help="kernel repository URL (or a local path in tests)")
    ap.add_argument("--repo", default=".", help="local git repository to work in (refs under refs/lanes-landing/)")
    ap.add_argument("--live", action="store_true", help="push; also needs LANES_LANDING=on in the environment")
    ap.add_argument("--kernel-api-repo", default="", help="owner/name for pull requests; --live needs it, a dry run reads them")
    ap.add_argument("--holder", default="", help="who lands; take and release need a spare's name here")
    ap.add_argument("--rest", action="store_true", help="take: only for what the first lander leaves to the spare (README)")
    ap.add_argument("--details", default="", help="file for every branch, its reason and any error: private")
    a = ap.parse_args(argv)
    live = a.live and os.environ.get("LANES_LANDING") == "on"
    if a.live and not live:
        print("lanes-landing: --live without LANES_LANDING=on: dry run (the switch is off)")
    details = lambda text: Path(a.details).write_text(text) if a.details else None  # noqa: E731
    landing = None
    try:
        cfg = load_config()
        env = auth_env([(a.transport, os.environ.get("LANDING_TRANSPORT_TOKEN", "")),
                        (a.kernel, os.environ.get("LANDING_KERNEL_TOKEN", ""))])
        api = Api(a.kernel_api_repo, os.environ.get("LANDING_KERNEL_TOKEN", ""),
                  os.environ.get("GITHUB_API_URL", "https://api.github.com")) if a.kernel_api_repo else None
        if live and not api:
            raise LandingError("--live needs --kernel-api-repo: nothing is approved before its checks are green")
        if a.command != "run" and a.holder in ("", cfg["first_lander"]):
            ap.error("take and release are the spare's: --holder with a name that is not first_lander")
        if a.rest and a.command != "take":
            ap.error("--rest goes with take: a run lands everything")
        turn = lease_for(Git(Path(a.repo), env), cfg, a.kernel, a.holder or cfg["first_lander"], a.rest)
        if a.command != "run":
            return 0 if a.command == "release" and turn.release() is None or a.command == "take" and turn.take() else 3
        landing = Landing(turn.git, cfg, a.transport, a.kernel, live, api, turn=turn if live else None)
        landing.run()
        failed = ""
    except Exception as e:  # its text can quote a private branch, file or line: the log gets the kind of error only
        failed = f"lanes-landing: stopped by {type(e).__name__}; run it with --details on our own machine to see why"
        details(traceback.format_exc())
    results = landing.results if landing else []
    waited = ["Another lander holds the lease: this run landed nothing more."] if landing and landing.waited else []
    lines = report(results) + waited + ([failed] if failed else [])
    print("\n".join(lines))
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
            f.write("## Lanes landing" + (" (dry run)" if not live else "") + "\n\n" + "\n".join(lines) + "\n")
    if not failed:
        details("".join(json.dumps({"branch": r.branch, "outcome": r.outcome, "reason": r.reason, **r.extra,
                                    "kernel_sha": r.kernel_sha}) + "\n" for r in results))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
