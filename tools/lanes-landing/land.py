#!/usr/bin/env python3
"""Lanes landing (tools/lanes-landing/README.md): ports reviewed lane branches to kernel pull requests and approves
them for the kernel merge queue, with no orchestrator turn.

A lane pushes its branch to the transport repository. An independent reviewer (config.toml `reviewers`) approves
exactly one commit with an annotated tag on transport, the same name the kernel queue uses:

    approved/<branch>/<first 12 hex digits>      message lines:  reviewer: rev2 / tier: 2 / verdict: APPROVE

For each such tag, oldest first, `run` checks the gates and, when every one passes, builds ONE commit on kernel main
(the tree of main merged with the branch, author and committer the kernel bot), pushes it as <branch> to the kernel
repository, opens the pull request and pushes the kernel approval tag approved/<branch>/<ported sha12>. The kernel
merge queue then tests and lands it as for any other approval. Nothing is pushed unless --live is given AND the
environment says LANES_LANDING=on (the kill switch, a repository variable in the workflow).

Outcomes, one per approval tag (none of them deletes the transport tag; the next run decides again):
  ported         pushed branch, pull request and kernel approval tag          (would-port without --live)
  already        the kernel branch already holds this approval's port
  foreign        a kernel branch of that name exists and the landing never wrote it (no Lanes-Approval trailer)
  merged         main already contains the branch's changes
  full           max_in_flight kernel approvals are waiting; retried next run
  invalid        tag name, a lightweight tag, a sha that does not match, or missing reviewer / tier / verdict
  stale          the branch head is no longer the approved commit
  no-lane        no lane in config.toml owns the branch's prefix
  unknown-reviewer, self-review, tier
  conflict       the branch does not merge cleanly into kernel main
  protected      the change touches a protected path (config.toml `protected`): the orchestrator lands it
  unowned        the change touches a path outside the lane's `owns`
  leak           the leak check refuses the ported commit (text or message)
Tokens arrive in the environment (LANDING_TRANSPORT_TOKEN, LANDING_KERNEL_TOKEN), never on a command line.
"""
from __future__ import annotations

import argparse
import base64
import json
import os
import re
import subprocess
import sys
import tomllib
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "leak-check"))
import check as leak_check  # noqa: E402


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

    def run(self, *args: str, check: bool = True, input: str | None = None) -> subprocess.CompletedProcess:
        p = subprocess.run(["git", "-C", str(self.repo), *args], capture_output=True, text=True, env=self.env,
                           input=input)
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


def parse_name(git: Git, tag: str, cfg: dict) -> tuple[str, str]:
    prefix, n = cfg["tag_prefix"], cfg["short_sha_len"]
    if not tag.startswith(prefix):
        raise LandingError(f"does not start with {prefix}")
    branch, _, short = tag[len(prefix):].rpartition("/")
    if not re.fullmatch(rf"[0-9a-f]{{{n}}}", short):
        raise LandingError(f"the last part must be {n} lowercase hex digits")
    if not valid_branch(git, branch, cfg):
        raise LandingError("not a branch name the landing accepts")
    return branch, short


FIELD = re.compile(r"^(reviewer|tier|verdict|title):[ \t]*(.*?)[ \t]*$", re.M)


def tag_fields(message: str) -> dict:
    fields: dict = {}
    for k, v in FIELD.findall(message):
        fields.setdefault(k, v)  # the first line of each name counts
    return fields


def lane_of(branch: str, cfg: dict) -> dict | None:
    best, size = None, -1
    for lane in cfg.get("lane", []):
        for p in lane["prefixes"]:
            if branch.startswith(p) and len(p) > size:
                best, size = lane, len(p)
    return best


@dataclass
class Result:
    tag: str
    outcome: str
    reason: str = ""
    branch: str = ""
    kernel_sha: str = ""
    extra: dict = field(default_factory=dict)

    def row(self) -> str:
        return f"| `{self.tag}` | {self.outcome} | {self.reason} | {self.kernel_sha[:12]} |"


# ---- the run -----------------------------------------------------------------------------------------------------

T, K = "refs/lanes-landing/transport", "refs/lanes-landing/kernel"


class Landing:
    def __init__(self, git: Git, cfg: dict, transport: str, kernel: str, live: bool, api=None):
        self.git, self.cfg, self.transport, self.kernel, self.live, self.api = git, cfg, transport, kernel, live, api
        self.results: list[Result] = []

    def fetch(self) -> None:
        p = self.cfg["tag_prefix"]
        self.git.run("fetch", "--quiet", "--no-tags", "--prune", "--force", self.transport,
                     f"+refs/heads/*:{T}/heads/*", f"+refs/tags/{p}*:{T}/tags/{p}*")
        self.git.run("fetch", "--quiet", "--no-tags", "--prune", "--force", self.kernel,
                     f"+refs/heads/*:{K}/heads/*", f"+refs/tags/{p}*:{K}/tags/{p}*")

    def approvals(self) -> list[tuple[str, str]]:
        """(tag name, object type), oldest tag first (tagger date; a lightweight tag sorts by its commit's date)."""
        out = self.git.out("for-each-ref", "--sort=creatordate", "--format=%(refname)%09%(objecttype)",
                           f"{T}/tags/")
        rows = []
        for line in out.splitlines():
            ref, kind = line.split("\t")
            rows.append((ref[len(f"{T}/tags/"):], kind))
        return rows

    def in_flight(self) -> int:
        return len(self.git.out("for-each-ref", "--format=%(refname)", f"{K}/tags/").splitlines())

    def decide(self, tag: str, kind: str) -> Result:
        cfg, git = self.cfg, self.git
        try:
            branch, short = parse_name(git, tag, cfg)
        except LandingError as e:
            return Result(tag, "invalid", str(e))
        r = Result(tag, "", branch=branch)
        if kind != "tag":
            r.outcome, r.reason = "invalid", "a lightweight tag: approvals are annotated (reviewer, tier, verdict)"
            return r
        sha = git.ref(f"{T}/tags/{tag}")
        if not sha or not sha.startswith(short):
            r.outcome, r.reason = "invalid", "the tag does not point at the commit its name says"
            return r
        f = tag_fields(git.out("for-each-ref", "--format=%(contents)", f"{T}/tags/{tag}"))
        if f.get("verdict") != "APPROVE" or not f.get("reviewer") or not re.fullmatch(r"[0-9]+", f.get("tier", "")):
            r.outcome, r.reason = "invalid", "the tag message needs reviewer:, tier: and verdict: APPROVE"
            return r
        lane = lane_of(branch, cfg)
        if lane is None:
            r.outcome, r.reason = "no-lane", "no lane in config.toml owns this branch prefix"
            return r
        reviewer, tier = f["reviewer"], int(f["tier"])
        if reviewer == lane["key"]:
            r.outcome, r.reason = "self-review", f"lane {lane['key']} approved its own branch"
            return r
        if reviewer not in cfg["reviewers"]:
            r.outcome, r.reason = "unknown-reviewer", f"{reviewer!r} is not a reviewer in config.toml"
            return r
        if tier not in cfg["tiers"]:
            r.outcome, r.reason = "tier", f"tier {tier} does not land without the orchestrator"
            return r
        head = git.ref(f"{T}/heads/{branch}")
        if head != sha:
            r.outcome, r.reason = "stale", "the branch head is no longer the approved commit"
            return r
        main = git.ref(f"{K}/heads/{cfg['target']}")
        if not main:
            raise LandingError(f"kernel has no {cfg['target']}")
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
        bad = [p for p in changed if not matches(p, lane["owns"])]
        if bad:
            r.outcome, r.reason = "unowned", f"lane {lane['key']} does not own {', '.join(bad[:5])}"
            return r
        old = git.ref(f"{K}/heads/{branch}")
        trailer = f"Lanes-Approval: {short}"
        if old:
            body = git.out("log", "-1", "--format=%B", old).splitlines()
            if trailer in body:
                r.outcome, r.reason, r.kernel_sha = "already", "the kernel branch holds this approval's port", old
                return r
            if not any(line.startswith("Lanes-Approval: ") for line in body):
                r.outcome, r.reason = "foreign", "a kernel branch of that name exists that the landing did not write"
                return r
        if self.in_flight() >= cfg["max_in_flight"]:
            r.outcome, r.reason = "full", f"{cfg['max_in_flight']} kernel approvals are waiting; retried next run"
            return r
        message = self.message(main, sha, f, trailer)
        commit = self.commit(tree, main, message)
        hits = self.leaks(main, commit, message)
        if hits:
            r.outcome, r.reason = "leak", f"the leak check refuses {hits}"
            return r
        r.kernel_sha = commit
        r.extra = {"reviewer": reviewer, "tier": tier, "title": message.splitlines()[0], "old": old or ""}
        r.outcome, r.reason = ("ported", "") if self.live else ("would-port", "the switch is off (dry run)")
        return r

    def message(self, main: str, sha: str, fields: dict, trailer: str) -> str:
        log = self.git.out("log", "--reverse", "--no-merges", "--format=%H", f"{main}..{sha}").splitlines()
        title = fields.get("title") or (self.git.out("log", "-1", "--format=%s", log[0]) if log else "")
        title = title.strip() or "Lane change"
        co: list[str] = []
        for c in log:
            for line in self.git.out("log", "-1", "--format=%B", c).splitlines():
                if line.startswith("Co-Authored-By:") and line not in co:
                    co.append(line)
        return "\n".join([title, "", trailer, *co]) + "\n"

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
        cfg, git = self.cfg, self.git
        new_tag = f"{cfg['tag_prefix']}{r.branch}/{r.kernel_sha[:cfg['short_sha_len']]}"
        env = dict(git.env)
        for who in ("COMMITTER",):
            env[f"GIT_{who}_NAME"], env[f"GIT_{who}_EMAIL"] = cfg["bot_name"], cfg["bot_email"]
        msg = f"reviewer: {r.extra['reviewer']}\ntier: {r.extra['tier']}\nverdict: APPROVE\nported by lanes landing\n"
        p = subprocess.run(["git", "-C", str(git.repo), "tag", "-a", "-f", "-F", "-", f"lanes-landing/{new_tag}",
                            r.kernel_sha], input=msg, capture_output=True, text=True, env=env)
        if p.returncode != 0:
            raise LandingError(f"tag failed: {p.stderr.strip()}")
        lease = f"--force-with-lease=refs/heads/{r.branch}:{r.extra['old']}"
        git.run("push", "--quiet", "--no-verify", lease, self.kernel, f"{r.kernel_sha}:refs/heads/{r.branch}")
        if self.api:
            self.api.open_pr(r.branch, cfg["target"], r.extra["title"],
                             f"Tier {r.extra['tier']}, approved by lane {r.extra['reviewer']} (independent review). "
                             "Ported by tools/lanes-landing; it lands through the merge queue.")
        git.run("push", "--quiet", "--no-verify", self.kernel,
                f"refs/tags/lanes-landing/{new_tag}:refs/tags/{new_tag}")
        git.run("tag", "-d", f"lanes-landing/{new_tag}")
        r.extra["kernel_tag"] = new_tag

    def run(self) -> list[Result]:
        self.fetch()
        for tag, kind in self.approvals():
            r = self.decide(tag, kind)
            if r.outcome == "ported":
                self.push(r)
                self.fetch()  # in_flight counts the tag just pushed
            self.results.append(r)
        return self.results


class Api:
    """The kernel repository's pull requests (REST, the kernel token)."""

    def __init__(self, repo: str, token: str, base: str = "https://api.github.com"):
        self.repo, self.token, self.base = repo, token, base

    def call(self, method: str, path: str, body: dict | None = None):
        req = urllib.request.Request(f"{self.base}/repos/{self.repo}{path}", method=method,
                                     data=json.dumps(body).encode() if body is not None else None,
                                     headers={"Authorization": f"Bearer {self.token}",
                                              "Accept": "application/vnd.github+json"})
        with urllib.request.urlopen(req, timeout=30) as resp:
            return json.load(resp)

    def open_pr(self, branch: str, base: str, title: str, body: str) -> None:
        owner = self.repo.split("/")[0]
        if self.call("GET", f"/pulls?state=open&head={owner}:{branch}"):
            return
        self.call("POST", "/pulls", {"head": branch, "base": base, "title": title, "body": body})


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("command", choices=["run"])
    ap.add_argument("--transport", required=True, help="transport repository URL (or a local path in tests)")
    ap.add_argument("--kernel", required=True, help="kernel repository URL (or a local path in tests)")
    ap.add_argument("--repo", default=".", help="local git repository to work in (refs under refs/lanes-landing/)")
    ap.add_argument("--live", action="store_true", help="push; also needs LANES_LANDING=on in the environment")
    ap.add_argument("--kernel-api-repo", default="", help="owner/name for pull requests; empty = open none")
    a = ap.parse_args(argv)
    live = a.live and os.environ.get("LANES_LANDING") == "on"
    if a.live and not live:
        print("lanes-landing: --live without LANES_LANDING=on: dry run (the switch is off)")
    cfg = load_config()
    env = auth_env([(a.transport, os.environ.get("LANDING_TRANSPORT_TOKEN", "")),
                    (a.kernel, os.environ.get("LANDING_KERNEL_TOKEN", ""))])
    api = Api(a.kernel_api_repo, os.environ.get("LANDING_KERNEL_TOKEN", "")) if a.kernel_api_repo and live else None
    results = Landing(Git(Path(a.repo), env), cfg, a.transport, a.kernel, live, api).run()
    lines = ["| approval | outcome | reason | kernel commit |", "|---|---|---|---|", *[r.row() for r in results]]
    print("\n".join(lines) if results else "lanes-landing: no approval tags")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
            f.write("## Lanes landing" + (" (dry run)" if not live else "") + "\n\n" + "\n".join(lines) + "\n")
    for r in results:
        print(json.dumps({"tag": r.tag, "outcome": r.outcome, "reason": r.reason, "kernel_sha": r.kernel_sha}))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except LandingError as e:
        print(f"lanes-landing: {e}", file=sys.stderr)
        sys.exit(1)
