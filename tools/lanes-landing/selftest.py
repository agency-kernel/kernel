#!/usr/bin/env python3
"""Self-test of tools/lanes-landing/land.py: local bare repositories stand in for transport and the kernel.

Verdicts are posted in inbox files on transport, as the reviewer lanes do. Every gate gets
a planted approval that must be refused with its own outcome, and nothing may reach the kernel
repository unless the switch is on. Seconds, no network. Run: python3 tools/lanes-landing/selftest.py
"""
from __future__ import annotations

import copy
import datetime as dt
import hashlib
import http.server
import json
import os
import subprocess
import sys
import tempfile
import threading
import urllib.parse
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import inbox  # noqa: E402
import land  # noqa: E402

FAILS: list[str] = []
BOT = "agency-kernel-bot[bot]"
NOW = dt.datetime.now(dt.timezone.utc)
HOLD_FILES = {"priority-branches.txt": "", "port-failed-parked.txt": "", "queue-exclude.txt": "",
              "review-queue.json": '{"items": []}'}


def expect(ok: bool, what: str) -> None:
    print(("ok   " if ok else "FAIL ") + what)
    if not ok:
        FAILS.append(what)


def sh(cwd: Path, *args: str, input: str | None = None, env: dict | None = None) -> str:
    e = dict(os.environ, GIT_AUTHOR_NAME="lane", GIT_AUTHOR_EMAIL="lane@example.test", GIT_COMMITTER_NAME="lane",
             GIT_COMMITTER_EMAIL="lane@example.test", GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
    e.update(env or {})
    p = subprocess.run(["git", "-C", str(cwd), *args], capture_output=True, text=True, input=input, env=e)
    if p.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)}: {p.stderr}")
    return p.stdout.strip()


class FakeApi:
    """The kernel's pull requests: open ones hold what their branch holds; checks are green unless a case says."""

    def __init__(self, kernel: Path):
        self.kernel, self.prs, self.state, self.shut = kernel, {}, {}, []
        self.heads: dict[str, str] = {}  # a head pushed after the run fetched
        self.drafts: set[str] = set()

    def open_prs(self) -> list[dict]:
        return [{"branch": b, "sha": self.heads.get(b) or sh(self.kernel, "rev-parse", f"refs/heads/{b}"),
                 "draft": b in self.drafts} for b in self.prs]

    def checks(self, sha: str) -> str:
        return self.state.get(sha, self.state.get("*", "green"))

    def closed(self, branch: str, sha: str) -> bool:
        return (branch, sha) in self.shut

    def open_pr(self, branch: str, base: str, title: str, body: str) -> None:
        self.prs[branch] = (title, body)


class World:
    """kernel.git (main), transport.git (main mirror + lane branches), a lane clone, the landing's work repo."""

    def __init__(self, root: Path):
        self.root = root
        root.mkdir(parents=True)
        self.kernel, self.transport = root / "kernel.git", root / "transport.git"
        for bare in (self.kernel, self.transport):
            sh(root, "init", "-q", "--bare", "-b", "main", str(bare))
        self.lane = root / "lane"
        sh(root, "init", "-q", "-b", "main", str(self.lane))
        self.write({"README.md": "kernel\n", "src/a.txt": "one\ntwo\nthree\n", ".github/workflows/ci.yml": "x: 1\n"})
        sh(self.lane, "add", "-A")
        sh(self.lane, "commit", "-qm", "base")
        for bare in (self.kernel, self.transport):
            sh(self.lane, "push", "-q", str(bare), "main")
        self.work = root / "work"
        sh(root, "init", "-q", str(self.work))
        self.boxes: dict[str, str] = {k: "" for k in ("rev1", "rev2", "proc", "kd1")}
        self.files = dict(HOLD_FILES)
        self.api = FakeApi(self.kernel)
        self.minute = 0
        self.publish()

    def write(self, files: dict) -> None:
        for p, text in files.items():
            f = self.lane / p
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_text(text)

    def branch(self, name: str, files: dict, base: str = "main", msg: str = "Lane change") -> str:
        sh(self.lane, "switch", "-q", "-C", name, base)
        self.write(files)
        sh(self.lane, "add", "-A")
        sh(self.lane, "commit", "-qm", msg)
        sh(self.lane, "push", "-q", "-f", str(self.transport), f"{name}:{name}")
        return sh(self.lane, "rev-parse", "HEAD")

    def coordination(self, branch: str, files: dict) -> None:
        """Write an orphan coordination branch of transport (no checkout)."""
        rows = []
        for path, text in sorted(files.items()):
            blob = sh(self.lane, "hash-object", "-w", "--stdin", input=text)
            rows.append((path, blob))
        idx = {"GIT_INDEX_FILE": str(self.root / "idx")}
        (self.root / "idx").unlink(missing_ok=True)
        for path, blob in rows:
            sh(self.lane, "update-index", "--add", "--cacheinfo", f"100644,{blob},{path}", env=idx)
        commit = sh(self.lane, "commit-tree", sh(self.lane, "write-tree", env=idx), "-m", "notes")
        sh(self.lane, "push", "-q", "-f", str(self.transport), f"{commit}:refs/heads/{branch}")

    def publish(self) -> None:
        self.coordination("briefs/inbox", {f"inbox/{k}.md": t for k, t in self.boxes.items()})
        self.coordination("briefs/ops", self.files)

    def post(self, box: str, text: str, ago: float | None = None, head: str = "") -> None:
        """A post on top of an inbox. Each is a minute newer than the last one, all within the last hours."""
        self.minute += 1
        at = NOW - (dt.timedelta(minutes=300 - self.minute) if ago is None else dt.timedelta(hours=ago))
        self.boxes[box] = f"## {head}{at:%d %b %H:%M}Z\n\n{text}\n\n" + self.boxes.get(box, "")

    def approve(self, branch: str, sha: str, tier: int = 2, by: str = "rev1", verdict: str = "APPROVE",
                ago: float | None = None) -> str:
        self.post(by, f"VERDICT {branch} {sha[:12]}: {verdict} (tier {tier}, round 1)", ago)
        return branch

    def kernel_refs(self) -> dict:
        out = sh(self.kernel, "for-each-ref", "--format=%(refname) %(objectname)")
        return {k: v for k, v in (line.split(" ") for line in out.splitlines()) if not k.startswith("refs/lanes-landing/")}

    def landing(self, cfg: dict, live: bool) -> land.Landing:
        git = land.Git(self.work, land.auth_env([]))
        return land.Landing(git, cfg, str(self.transport), str(self.kernel), live, self.api)

    def run(self, cfg: dict, live: bool = False) -> dict:
        self.publish()
        return {r.branch: r for r in self.landing(cfg, live).run()}


def config(**over) -> dict:
    cfg = land.load_config()
    cfg = copy.deepcopy(cfg)
    cfg.update(over)
    return cfg


def case_config() -> None:
    cfg = land.load_config()
    expect(cfg["tag_prefix"] == "approved/" and cfg["short_sha_len"] == 12, "config: the kernel queue's tag form")
    expect(".github/**" in cfg["protected"] and "tools/lanes-landing/**" in cfg["protected"],
           "config: workflows and the landing itself are protected")
    for path in ("tools/ci/changes.py", "deny.toml", "tools/licences/gate.py", "tools/regen.sh", "scripts/mutate.sh",
                 "tools/contract/bump.py"):
        expect(land.matches(path, cfg["protected"]), f"config: {path} (a required check's verdict) is protected")
    expect(1 not in cfg["tiers"], "config: tier 1 does not land without the orchestrator (owner decision pending)")


def case_globs() -> None:
    expect(land.matches(".github/workflows/ci.yml", [".github/**"]), "glob: ** crosses directories")
    expect(not land.matches("docs/a/b.md", ["docs/*.md"]), "glob: * stays in one segment")
    expect(not land.matches("x.github/y", [".github/**"]), "glob: anchored at the start")
    expect(land.matches("docs/x.md", ["docs/*.md"]), "glob: * matches a file name")


def case_auth() -> None:
    env = land.auth_env([("https://example.test/k.git", "s3cret"), ("/local/path", "other")])
    keys = [env[f"GIT_CONFIG_KEY_{i}"] for i in range(int(env["GIT_CONFIG_COUNT"]))]
    expect("http.https://example.test/k.git.extraheader" in keys, "auth: a header for the https remote only")
    expect(not any("other" in v for k, v in env.items() if k.startswith("GIT_CONFIG_VALUE")),
           "auth: no header for a non-https remote")
    expect(env["GIT_TERMINAL_PROMPT"] == "0", "auth: git never prompts")


def case_flow(root: Path) -> None:
    w = World(root / "flow")
    cfg = config()
    sha = w.branch("proc/good", {"src/b.txt": "new\n"}, msg="Good change\n\nCo-Authored-By: A <a@example.test>\n"
                   "Claude-Session: https://example.test/s/1\n")
    tag = w.approve("proc/good", sha)
    before = w.kernel_refs()
    res = w.run(cfg, live=False)
    expect(res[tag].outcome == "would-port", f"switch off: would-port ({res[tag].outcome} {res[tag].reason})")
    expect(w.kernel_refs() == before, "switch off: nothing reaches the kernel repository")

    res = w.run(cfg, live=True)
    r = res[tag]
    expect(r.outcome == "ported", f"clean approval: ported ({r.outcome} {r.reason})")
    refs = w.kernel_refs()
    head = refs.get("refs/heads/proc/good", "")
    main = refs["refs/heads/main"]
    expect(head == r.kernel_sha, "ported: the kernel branch is the ported commit")
    ktag = f"refs/tags/approved/proc/good/{head[:12]}"
    expect(ktag not in refs, "ported: no approval tag before the pull request's checks are green")
    expect(f"Ported from lane head {sha}." in w.api.prs["proc/good"][1], "ported: the pull request names the lane's commit")
    expect(sh(w.kernel, "rev-parse", f"{head}^@") == main, "ported: one commit, its parent is kernel main")
    expect(sh(w.kernel, "log", "-1", "--format=%an|%cn", head) == f"{BOT}|{BOT}", "ported: author and committer the bot")
    expect(sh(w.kernel, "rev-parse", f"{head}^{{tree}}") == sh(w.transport, "rev-parse", f"{sha}^{{tree}}"),
           "ported: the tree is main merged with the branch")
    body = sh(w.kernel, "log", "-1", "--format=%B", head)
    expect(body.splitlines()[0] == "Good change", "ported: the title is the newest subject of the branch")
    expect("Co-Authored-By: A <a@example.test>" in body and "Claude-Session" not in body,
           "ported: co-author kept, session link dropped")

    for state, want in (("pending", "checks"), ("red", "red")):
        w.api.state["*"] = state
        res = w.run(cfg, live=True)
        expect(res[tag].outcome == want and w.kernel_refs() == refs, f"checks {state}: not approved ({res[tag].outcome})")
    w.api.state["*"] = "green"
    w.api.heads["proc/good"] = "f" * 40
    res = w.run(cfg, live=True)
    expect(res[tag].outcome == "checks" and w.kernel_refs() == refs,
           f"green, of a commit pushed since the fetch: the port is not approved ({res[tag].outcome})")
    w.api.heads.clear()
    w.api.drafts.add("proc/good")
    res = w.run(cfg, live=True)
    expect(res[tag].outcome == "draft" and w.kernel_refs() == refs, f"a draft: held, not pushed again ({res[tag].outcome})")
    w.api.drafts.clear()
    w.files["queue-exclude.txt"] = f"proc/good {head[:9]} waits\n"
    res = w.run(cfg, live=True)
    expect(res[tag].outcome == "held" and w.kernel_refs() == refs,
           f"a commit kept out of the queue: not approved ({res[tag].outcome})")
    w.files["queue-exclude.txt"] = ""
    res = w.run(cfg, live=False)
    expect(res[tag].outcome == "would-approve" and w.kernel_refs() == refs, f"green, dry run: no tag ({res[tag].outcome})")
    res = w.run(cfg, live=True)
    refs = w.kernel_refs()
    expect(res[tag].outcome == "approved" and ktag in refs, f"green: the tag names the ported commit ({res[tag].outcome})")
    expect(sh(w.kernel, "cat-file", "-t", refs.get(ktag, main)) == "tag", "approved: the kernel tag is annotated")
    res = w.run(cfg, live=True)
    expect(res[tag].outcome == "already", f"the run after: already ({res[tag].outcome})")
    expect(w.kernel_refs() == refs, "the run after: nothing pushed again")

    # The queue refuses the commit: its tag goes, its log says why.
    sh(w.kernel, "update-ref", "-d", ktag)
    log = sh(w.kernel, "hash-object", "-w", "--stdin", input=f"| when | `{ktag[10:]}` | {head[:9]} | red | test |\n")
    tree = sh(w.kernel, "mktree", input=f"100644 blob {log}\tmerge-queue.log.md\n")
    tree = sh(w.kernel, "mktree", input=f"040000 tree {tree}\tdocs\n")
    sh(w.kernel, "update-ref", "refs/heads/merge-queue-log", sh(w.kernel, "commit-tree", tree, "-m", "log"))
    refs = w.kernel_refs()
    res = w.run(cfg, live=True)
    expect(res[tag].outcome == "returned" and w.kernel_refs() == refs,
           f"refused by the queue: the same commit is not approved again ({res[tag].outcome})")

    # Someone closes the pull request (its branch stays): only a new approval ports again.
    pr = w.api.prs.pop("proc/good")
    w.api.shut.append(("proc/good", sha))
    sh(w.kernel, "update-ref", "-d", "refs/heads/proc/good")
    refs = w.kernel_refs()
    res = w.run(cfg, live=True)
    expect(res[tag].outcome == "closed" and w.kernel_refs() == refs, f"closed by hand: not ported again ({res[tag].outcome})")
    w.api.prs["proc/good"] = pr
    sh(w.kernel, "update-ref", "refs/heads/proc/good", head)

    # A newer approval of the same branch replaces the port (the kernel queue drops the old one as stale).
    sha2 = w.branch("proc/good", {"src/b.txt": "newer\n"}, base="proc/good", msg="More")
    tag2 = w.approve("proc/good", sha2)
    res = w.run(cfg, live=True)
    expect(res[tag2].outcome == "ported", f"new approval of a ported branch: ported again ({res[tag2].outcome})")
    expect(w.kernel_refs()["refs/heads/proc/good"] == res[tag2].kernel_sha, "re-port: the branch moved to it")


def case_gates(root: Path) -> None:
    w = World(root / "gates")
    w.boxes["rev3"] = ""
    cfg = config()
    planted = {}
    s = w.branch("proc/stale", {"src/s.txt": "1\n"})
    planted["stale"] = w.approve("proc/stale", s)
    w.branch("proc/stale", {"src/s.txt": "2\n"}, base="proc/stale")
    s = w.branch("rev3/self", {"src/x.txt": "1\n"})
    planted["self-review"] = w.approve("rev3/self", s, by="rev3")
    s = w.branch("proc/tier", {"src/t.txt": "1\n"})
    planted["tier"] = w.approve("proc/tier", s, tier=9)
    s = w.branch("zz/nolane", {"src/z.txt": "1\n"})
    planted["no-lane"] = w.approve("zz/nolane", s)
    s = w.branch("proc/old", {"src/o.txt": "1\n"})
    planted["old"] = w.approve("proc/old", s, ago=49)
    s = w.branch("proc/asked", {"src/q.txt": "1\n"})
    planted["held-lane"] = w.approve("proc/asked", s)
    w.post("proc", "Please do not land proc/asked yet.")
    for name in ("parked", "excluded-2"):
        s = w.branch(f"proc/{name}", {f"src/{name}.txt": "1\n"})
        planted[f"held-{name}"] = w.approve(f"proc/{name}", s)
        if name == "parked":
            w.files["port-failed-parked.txt"] = f"# note\nproc/parked {s[:9]} replaced\n"
    w.files["queue-exclude.txt"] = "proc/excluded * HOLD: waits\n"
    s = w.branch("proc/below", {"src/below.txt": "1\n"})
    w.files["review-queue.json"] = json.dumps({"items": [{"branch": "proc/below", "sha": s}]})
    s = w.branch("proc/top", {"src/top.txt": "1\n"}, base="proc/below")
    planted["stacked"] = w.approve("proc/top", s)
    s = w.branch("proc/conflict", {"src/a.txt": "lane\n"})
    planted["conflict"] = w.approve("proc/conflict", s)
    s = w.branch("proc/wf", {".github/workflows/ci.yml": "x: 2\n"})
    planted["protected"] = w.approve("proc/wf", s)
    s = w.branch("proc/landing", {"tools/lanes-landing/config.toml": "max_in_flight = 99\n"})
    planted["protected-landing"] = w.approve("proc/landing", s)
    s = w.branch("proc/merged", {"src/merged.txt": "1\n"}, msg="lands another way")
    planted["merged"] = w.approve("proc/merged", s)
    s = w.branch("proc/main", {"src/m.txt": "1\n"})
    planted["invalid-main"] = w.approve("main", s)
    s = w.branch("proc/tier1", {"src/t1.txt": "1\n"})
    planted["tier-1"] = w.approve("proc/tier1", s, tier=1)
    # Files the queue's required checks take their verdict from (they run from the merge commit).
    s = w.branch("proc/ci-gate", {"tools/ci/changes.py": "print('rust=false')\n"})
    planted["protected-ci"] = w.approve("proc/ci-gate", s)
    s = w.branch("proc/licences", {"deny.toml": "[licenses]\n"})
    planted["protected-deny"] = w.approve("proc/licences", s)
    # A kernel branch of the same name that the landing never wrote is not overwritten.
    s = w.branch("proc/clash", {"src/c.txt": "1\n"})
    planted["foreign"] = w.approve("proc/clash", s)
    sh(w.lane, "push", "-q", str(w.kernel), "main:refs/heads/proc/clash")
    # main moves under conflict: a.txt changes on kernel main after the lane branched.
    sh(w.lane, "switch", "-q", "main")
    w.write({"src/a.txt": "kernel moved\ntwo\nthree\n"})
    sh(w.lane, "commit", "-qam", "main moves")
    sh(w.lane, "merge", "-q", "--no-edit", "proc/merged")  # proc/merged reached main by another path
    sh(w.lane, "commit", "-q", "--allow-empty", "-m", "Merge proc/done (0123456789ab) via merge queue")
    sh(w.lane, "push", "-q", str(w.kernel), "main")
    s = w.branch("proc/done", {"src/done.txt": "1\n"})
    planted["landed"] = w.approve("proc/done", s)
    # A refusal, or a verdict that no reviewer inbox holds, is no approval at all.
    s = w.branch("proc/refused", {"src/r.txt": "1\n"})
    w.approve("proc/refused", s)
    w.approve("proc/refused", s, by="rev2", verdict="CHANGES NEEDED")
    s = w.branch("proc/copied", {"src/cp.txt": "1\n"})
    w.approve("proc/copied", s, by="proc")
    before = w.kernel_refs()
    res = w.run(cfg, live=True)
    for want, tag in planted.items():
        got = res[tag].outcome
        outcome = want if want in ("self-review", "no-lane") else want.split("-")[0]
        expect(got == outcome,
               f"gate {want}: refused as {got} ({res[tag].reason})")
    expect("proc/refused" not in res, "gate refused: a later CHANGES NEEDED ends the approval")
    expect("proc/copied" not in res, "gate copied: a verdict in a lane's own inbox counts for nothing")
    expect(w.kernel_refs() == before, "gates: no refused approval reaches the kernel repository")


def case_full_and_leak(root: Path) -> None:
    w = World(root / "full")
    cfg = config(max_open=1, green_free=0)
    for n in ("one", "two", "three", "four"):
        s = w.branch(f"proc/{n}", {f"src/{n}.txt": "1\n"})
        if n != "four":
            w.approve(f"proc/{n}", s)
    w.approve("proc/four", s, ago=9)
    w.files["priority-branches.txt"] = "proc/three  # fixes the queue\n"
    live = w.landing(cfg, True)
    w.publish()
    got = [(x.branch[5:], x.outcome) for x in live.run()]
    expect([n for n, _ in got] == ["three", "four", "one", "two"],
           f"order: a landing blocker first, then the oldest approval ({got})")
    expect(dict(got) == {"three": "ported", "four": "full", "one": "full", "two": "full"},
           f"in flight: the first ports, the others wait ({got})")
    expect("refs/heads/proc/four" not in w.kernel_refs(), "in flight: the waiting one pushed nothing")
    w.api.state["*"] = "red"
    expect(w.run(cfg)["proc/four"].outcome == "would-port", "in flight: a red pull request takes no place")
    w.api.state["*"] = "green"
    expect(w.run({**cfg, "green_free": 1})["proc/four"].outcome == "would-port", "in flight: a green one within green_free neither")
    expect(w.run(cfg)["proc/four"].outcome == "full", "in flight: a green one past green_free takes a place")
    w.api.state["*"] = "pending"
    w.api.heads["proc/three"] = "f" * 40
    expect(w.run(cfg)["proc/four"].outcome == "full", "in flight: a commit the run did not fetch takes a place")
    w.api.heads.clear()
    w.api.drafts.add("proc/three")
    expect(w.run(cfg)["proc/four"].outcome == "would-port", "in flight: a draft takes no place")
    w.api.drafts.clear()
    w.files["priority-branches.txt"] = "proc/three\nproc/two\n"
    res = w.run(cfg, live=True)
    expect(res["proc/two"].outcome == "ported" and res["proc/four"].outcome == "full",
           f"in flight: a landing blocker does not wait for a place ({res['proc/two'].outcome})")

    w2 = World(root / "leak")
    planted = "plantedleakword"
    real = land.leak_check.load_hashes
    land.leak_check.load_hashes = lambda: real() | {hashlib.sha256(planted.encode()).hexdigest()}
    try:
        s = w2.branch("proc/leaktext", {"src/l.txt": f"see {planted} here\n"})
        t3 = w2.approve("proc/leaktext", s)
        s = w2.branch("proc/leakmsg", {"src/m.txt": "fine\n"}, msg=f"About {planted}")
        t4 = w2.approve("proc/leakmsg", s)
        s = w2.branch("proc/leaktitle", {"src/n.txt": "fine\n"})
        t5 = w2.approve("proc/leaktitle", s)
        w2.post("proc", f"NEW: transport proc/leaktitle at {s[:9]}, tier 2\nTitle: {planted}")
        s = w2.branch(f"proc/{planted}", {"src/o.txt": "fine\n"})
        t6 = w2.approve(f"proc/{planted}", s)
        before = w2.kernel_refs()
        res = w2.run(config(), live=True)
    finally:
        land.leak_check.load_hashes = real
    expect(res[t3].outcome == "leak", f"leak in a file: refused ({res[t3].outcome})")
    expect(res[t4].outcome == "leak", f"leak in the commit message: refused ({res[t4].outcome})")
    expect(res[t5].outcome == "leak", f"leak in the lane's title: refused ({res[t5].outcome})")
    expect(res[t6].outcome == "leak", f"leak in the branch name: refused ({res[t6].outcome})")
    expect(w2.kernel_refs() == before, "leak: nothing reaches the kernel repository")


def case_switch(root: Path) -> None:
    w = World(root / "switch")
    s = w.branch("proc/sw", {"src/sw.txt": "1\n"})
    w.approve("proc/sw", s)
    w.publish()
    before = w.kernel_refs()
    argv = ["run", "--transport", str(w.transport), "--kernel", str(w.kernel), "--repo", str(w.work), "--live"]
    for value in ("", "off", "ON", "true", "dry"):
        env = dict(os.environ, LANES_LANDING=value) if value else {k: v for k, v in os.environ.items()
                                                                     if k != "LANES_LANDING"}
        p = subprocess.run([sys.executable, str(HERE / "land.py"), *argv], capture_output=True, text=True, env=env)
        expect(p.returncode == 0 and '| would-port |' in p.stdout and w.kernel_refs() == before,
               f"switch {value or 'unset'!s}: --live is a dry run")
    env = dict(os.environ, LANES_LANDING="on")
    p = subprocess.run([sys.executable, str(HERE / "land.py"), *argv], capture_output=True, text=True, env=env)
    expect(p.returncode == 1 and w.kernel_refs() == before, "switch on without the pull requests: nothing is pushed")
    hub = Hub()
    try:
        env.update(GITHUB_API_URL=hub.url, no_proxy="127.0.0.1", NO_PROXY="127.0.0.1")
        p = subprocess.run([sys.executable, str(HERE / "land.py"), *argv, "--kernel-api-repo", "o/k"], capture_output=True,
                           text=True, env=env)
        expect(p.returncode == 0 and '| ported |' in p.stdout and "refs/heads/proc/sw" in w.kernel_refs(),
               f"switch on and --live: ported {p.stderr[-300:]}")
        expect([(x["head"]["ref"], x["base"]) for x in hub.pulls] == [("proc/sw", "main")], "switch on: its pull request is open")
    finally:
        hub.close()


class Hub:
    """GitHub's REST answers for one repository, o/k, over HTTP: what land.Api really sends and reads."""

    def __init__(self):
        self.pulls: list[dict] = []
        self.runs: dict[str, list] = {}
        hub = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *a) -> None:
                pass

            def answer(self, body) -> None:
                data = json.dumps(body).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self) -> None:
                url = urllib.parse.urlsplit(self.path)
                q = dict(urllib.parse.parse_qsl(url.query))
                if url.path.endswith("/check-runs"):
                    found = hub.runs.get(url.path.split("/")[-2], [])
                else:
                    found = [p for p in hub.pulls if p["state"] == q["state"] and q.get("head", "").partition(":")[2]
                             in ("", p["head"]["ref"])]
                n, size = int(q["page"]), int(q["per_page"])
                part = found[(n - 1) * size:n * size]
                self.answer({"check_runs": part} if url.path.endswith("/check-runs") else part)

            def do_POST(self) -> None:
                b = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                hub.add(b["head"], "open", b["body"], base=b["base"])
                self.answer({})
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}"

    def add(self, branch: str, state: str, body: str = "", repo: str = "o/k", **more) -> None:
        self.pulls.append({"number": len(self.pulls) + 1, "state": state, "body": body, "merged_at": None,
                           "head": {"ref": branch, "sha": f"{len(self.pulls):040x}", "repo": {"full_name": repo}}, **more})

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


def case_api() -> None:
    hub = Hub()
    old = {k: os.environ.get(k) for k in ("no_proxy", "NO_PROXY")}
    os.environ.update(no_proxy="127.0.0.1", NO_PROXY="127.0.0.1")
    try:
        api = land.Api("o/k", "", hub.url)
        for k in range(101):
            hub.add(f"a/b{k}", "open")
        hub.add("a/fork", "open", repo="x/k")
        hub.add("a/draft", "open", draft=True)
        got = [(p["branch"], p["draft"]) for p in api.open_prs()]
        expect(got == [*((f"a/b{k}", False) for k in range(101)), ("a/draft", True)],
               f"api: every page, drafts marked, no fork's branch ({len(got)})")
        done = lambda c: {"status": "completed", "conclusion": c}  # noqa: E731
        run = {"status": "in_progress", "conclusion": None}
        cases = {"green": [done("success"), done("skipped")], "red": [done("success"), done("failure"), run],
                 "pending": [done("success"), run]}
        got = {}
        for name, runs in cases.items():
            hub.runs["c" * 40] = runs
            got[name] = api.checks("c" * 40)
        expect(got == {k: k for k in cases}, f"api: the state of a commit's checks ({got})")
        expect(api.checks("d" * 40) == "pending", "api: no check at all is not green")
        got = []
        for c in ("cancelled", "timed_out", "action_required", "stale", "startup_failure"):
            hub.runs["c" * 40] = [done("success"), done(c)]
            got.append(api.checks("c" * 40))
        expect(got == ["red"] * 5, f"api: a check that ended without a success is red ({got})")
        hub.runs["c" * 40] = [done("success")] * 100 + [done("failure")]
        expect(api.checks("c" * 40) == "red", "api: a failure on the second page counts")
        hub.add("a/shut", "closed", "Ported from lane head " + "1" * 40 + ". Tier 2")
        hub.add("a/done", "closed", "Ported from lane head " + "1" * 40 + ". Tier 2")
        hub.pulls[-1]["merged_at"] = "2026-12-29T10:00:00Z"
        expect([api.closed("a/shut", "1" * 40), api.closed("a/shut", "2" * 40), api.closed("a/done", "1" * 40)]
               == [True, False, False], "api: closed by hand is this lane commit's, and not merged")
    finally:
        hub.close()
        for k, v in old.items():
            os.environ.pop(k, None) if v is None else os.environ.__setitem__(k, v)


def case_other_lander(root: Path) -> None:
    """The orchestrator's own loop ports as the same bot, with no mark of this tool: its port is recognised by its tree."""
    w = World(root / "other")
    sha = w.branch("proc/theirs", {"src/t.txt": "1\n"})
    w.approve("proc/theirs", sha)
    bot = {f"GIT_{x}_{k}": v for x in ("AUTHOR", "COMMITTER") for k, v in
           (("NAME", BOT), ("EMAIL", land.load_config()["bot_email"]))}
    main = sh(w.lane, "rev-parse", "main")
    port = sh(w.lane, "commit-tree", f"{sha}^{{tree}}", "-p", main, "-m", "Their title", env=bot)
    sh(w.lane, "push", "-q", str(w.kernel), f"{port}:refs/heads/proc/theirs")
    w.api.prs["proc/theirs"], w.api.state["*"] = ("Their title", ""), "pending"
    before = w.kernel_refs()
    res = w.run(config(), live=True)
    expect(res["proc/theirs"].outcome == "checks" and w.kernel_refs() == before,
           f"other lander: its port of this approval is not made again ({res['proc/theirs'].outcome})")
    sha = w.branch("proc/theirs", {"src/t.txt": "2\n"}, base="proc/theirs")
    w.approve("proc/theirs", sha)
    res = w.run(config(), live=True)
    expect(res["proc/theirs"].outcome == "ported", f"other lander: a newer approval replaces it ({res['proc/theirs'].outcome})")


def case_public_log(root: Path) -> None:
    w = World(root / "public")
    s = w.branch("proc/shown", {"src/s.txt": "1\n"})
    w.approve("proc/shown", s)
    w.post("proc", f"NEW: transport proc/shown at {s[:9]}, tier 2\nTitle: A public title")
    s = w.branch("proc/secret-name", {"src/x.txt": "1\n"}, msg="Secret subject")
    w.approve("proc/secret-name", s)
    w.post("proc", "Do not land proc/secret-name: secret reason.")
    w.publish()
    details, summary = w.root / "details", w.root / "summary"
    argv = [sys.executable, str(HERE / "land.py"), "run", "--transport", str(w.transport), "--kernel", str(w.kernel),
            "--repo", str(w.work), "--details", str(details)]
    env = dict(os.environ, GITHUB_STEP_SUMMARY=str(summary))
    p = subprocess.run(argv, capture_output=True, text=True, env=env)
    log = p.stdout + p.stderr + summary.read_text()
    expect(p.returncode == 0 and "| `proc/shown` | would-port | A public title |" in log and "1 held" in log,
           f"public log: the branch to port with its title, the others as counts ({log[:300]})")
    expect("secret" not in log.lower(), "public log: a branch that is not ported is not named")
    expect("proc/secret-name" in details.read_text(), "public log: the reason is in the details file")
    w.files["review-queue.json"] = "secret{"
    w.publish()
    summary.unlink()
    p = subprocess.run(argv, capture_output=True, text=True, env=env)
    log = p.stdout + p.stderr + summary.read_text()
    expect(p.returncode == 1 and "stopped by JSONDecodeError" in log and "secret" not in log.lower() and "Traceback" not in log,
           f"public log: an error shows its kind only ({log[:300]})")
    del w.files["review-queue.json"]
    w.publish()
    before = w.kernel_refs()
    p = subprocess.run([*argv, "--live"], capture_output=True, text=True, env=dict(env, LANES_LANDING="on"))
    log = p.stdout + p.stderr + summary.read_text()
    expect(p.returncode == 1 and w.kernel_refs() == before, "no hold files: nothing lands")
    expect(str(w.transport) not in log, "public log: a git error does not name what it read")


def case_lease(root: Path) -> None:
    w = World(root / "lease")
    cfg = config()
    git = land.Git(w.work, land.auth_env([]))
    time = [NOW]
    ref = cfg["lease_ref"]

    def turn(who: str, rest: bool = False) -> land.lease.Lease:
        t = land.lease_for(git, cfg, str(w.kernel), who, rest)
        t.clock = lambda: time[0]
        return t
    first, spare, rest = turn("github"), turn("spare"), turn("spare", rest=True)
    after = lambda minutes: time.__setitem__(0, time[0] + dt.timedelta(minutes=minutes))  # noqa: E731
    expect(spare.take(), "lease: with no sign of the first lander at all, the spare lands")
    expect(not first.take(), "lease: the first lander waits while the spare's round runs")
    spare.release()
    expect(first.take(), "lease: then it takes over at once, with no silence to wait for")
    expect(first.take(), "lease: its holder takes it again before each port")
    spare.release()
    expect(first.read()[1]["holder"] == "github" and first.read()[1]["until"] > time[0], "lease: a release leaves another's alone")
    first.release()
    after(29)
    expect(not spare.take(), "lease: the spare does not land when the first one ended a round well 29 min ago")
    # What the first lander leaves to the spare does not wait for its silence, only for its round.
    expect(rest.take(), "lease: a healthy first lander leaves the spare a turn for the rest")
    expect(rest.take() and not first.take(), "lease: that turn is a round like any other")
    rest.release()
    after(0.5)
    expect(not spare.take(), "lease: a turn for the rest is no turn for everything")
    expect(first.take() and not rest.take(), "lease: no turn for the rest while the first one's round runs")
    first.release()
    after(31)
    expect(spare.take(), "lease: after 31 min of silence the spare lands")
    after(16)
    expect(first.take(), "lease: a spare that died in its round is no longer waited for once its lease ran out")
    first.release()
    # Rounds that fail, every ten minutes: given back each time, and no sign of life.
    for _ in range(4):
        after(10)
        broken = land.Landing(git, cfg, str(w.root / "none.git"), str(w.kernel), True, turn=turn("github"))
        try:
            broken.run()
            expect(False, "lease: a round that cannot read transport raises")
        except land.LandingError:
            pass
        expect(first.read()[1]["until"] <= time[0], "lease: a round that failed gives it back")
    expect(spare.take(), "lease: a first lander that fails every round does not keep the spare out")
    spare.release()
    expect(spare.take(), "lease: nor does the spare's own round")
    spare.release()
    old, _ = first.read()
    expect(first.write(old, time[0], time[0]) and not spare.write(old, time[0], time[0]),
           "lease: of two that take it from the same value, one is refused")
    sh(w.lane, "push", "-q", "-f", str(w.kernel), f"main:{ref}")
    expect(spare.read()[1] is None and spare.take(), "lease: a ref that holds no lease blocks nobody")

    s = w.branch("proc/x", {"src/x.txt": "1\n"})
    w.approve("proc/x", s)
    w.publish()
    before = w.kernel_refs()
    live = land.Landing(git, cfg, str(w.transport), str(w.kernel), True, w.api, turn=turn("github"))
    live.run()
    expect(live.waited and not hasattr(live, "approved") and w.kernel_refs() == before,
           "lease: a live run reads and lands nothing while the other one holds it")
    spare.release()
    lost = turn("github")
    real, n = lost.take, [0]

    def once() -> bool:
        n[0] += 1
        return real() if n[0] == 1 else False
    lost.take = once
    live = land.Landing(git, cfg, str(w.transport), str(w.kernel), True, w.api, turn=lost)
    live.run()
    expect(live.waited and "refs/heads/proc/x" not in w.kernel_refs(), "lease: a run that lost it before a port stops there")
    live = land.Landing(git, cfg, str(w.transport), str(w.kernel), True, w.api, turn=turn("github"))
    live.run()
    expect([x.outcome for x in live.results] == ["ported"], "lease: with it, the run ports")
    expect(first.read()[1]["until"] == time[0].replace(microsecond=0), "lease: a finished run gives it back")

    # The commands, on the real clock.
    def command(*argv: str, kernel: Path = w.kernel) -> tuple[int, str]:
        p = subprocess.run([sys.executable, str(HERE / "land.py"), *argv, "--repo", str(w.work), "--kernel", str(kernel)],
                           capture_output=True, text=True, env={**os.environ, "LANES_LANDING": "on"})
        return p.returncode, p.stdout
    sh(w.work, "push", "-q", str(w.kernel), f":{ref}")
    for name in ([], ["--holder", "github"]):
        code = command("take", *name)[0]
        expect(code == 2 and not first.read()[0], f"lease: take without a spare's name is refused ({name}: {code})")
    codes = [command("take", "--holder", who)[0] for who in ("spare", "other")]
    codes.append(command("take", "--holder", "spare", kernel=w.root / "none.git")[0])
    expect(codes == [0, 3, 1], f"lease: the command says 3 when it is not yours, and never 0 when it cannot read it ({codes})")
    run = ["run", "--transport", str(w.transport), "--kernel-api-repo", "o/k"]
    held = "Another lander holds the lease"
    expect(held in command(*run, "--live")[1], "lease: a live run by command asks for it")
    expect(held not in command(*run[:3])[1] and first.read()[1]["holder"] == "spare", "lease: a dry run asks for none")
    command("release", "--holder", "spare")
    now = dt.datetime.now(dt.timezone.utc)
    first.write(first.read()[0], now, now)
    codes = [command("take", *r, "--holder", "other")[0] for r in ([], ["--rest"])]
    expect(codes == [3, 0], f"lease: beside a healthy first lander the command gives a turn for the rest only ({codes})")
    code = command(*run, "--rest")[0]
    expect(code == 2, f"lease: a run lands everything, so it takes no --rest ({code})")


def case_inbox() -> None:
    now = dt.datetime(2026, 12, 29, 12, 0, tzinfo=dt.timezone.utc)
    box = lambda **t: inbox.Inboxes(t, "rev[0-9]*", now)  # noqa: E731
    v = {x.branch: (x.sha, x.ok, x.tier) for x in box(rev4="## 29 Dec 10:00Z\n\nVERDICT a/x 1111111, a/y 2222222 and a/z 3333333: "
         "APPROVE (tier 1)\nVERDICT a/n 4444444 (tier 2): APPROVE\n").verdicts()}
    expect(v == {"a/x": ("1111111", True, 1), "a/y": ("2222222", True, 1), "a/z": ("3333333", True, 1),
                 "a/n": ("4444444", True, 2)}, f"inbox: one line for several branches, a note before the colon ({v})")
    b = box(rev1="## 29 Dec 10:00Z\n\nVERDICT a/x 1111111: APPROVE\n", rev2="## 29 Dec 10:05Z\n\nVERDICT a/x 2222222: APPROVE\n")
    expect(b.approved({"a/x": "1" * 40})["a/x"].sha == "1111111", "inbox: a later approval of an older commit does not hide the head's")
    b = box(rev1="## 29 Dec 10:00Z\n\nVERDICT a/x 1111111: APPROVE\n", rev2="## 29 Dec 10:05Z\n\nVERDICT a/x 2222222: APPROVE\n"
            "## 29 Dec 10:00Z\n\nVERDICT a/x 3333333: CHANGES NEEDED\n")
    expect(b.approved({"a/x": "1" * 40})["a/x"].sha == "2222222", "inbox: a head refused at or after its approval stays refused")
    ok = "\n## 29 Dec 10:00Z\n\nVERDICT a/x 1111111: APPROVE\n"
    for said in ("CORRECTION to #7. VERDICT a/x 1111111: CHANGES NEEDED (tier 1)", "(from rev2) VERDICT a/x 1111111: CHANGES NEEDED",
                 "Again: VERDICT a/y 2222222 and a/x 1111111 (round 2): CHANGES NEEDED", "So **VERDICT `a/x` 1111111**: CHANGES NEEDED"):
        b = box(rev1=f"## 29 Dec 10:05Z\n\n{said}\n{ok}")
        expect("a/x" not in b.approved({"a/x": "1" * 40}), f"inbox: a refusal inside a sentence is read ({said})")
    b = box(rev1=f"## 29 Dec 10:05Z\n\nrev2 wrote \"VERDICT a/x 2222222: CHANGES NEEDED\" before.\n{ok}")
    expect("a/x" in b.approved({"a/x": "1" * 40}), "inbox: a quoted refusal of another commit does not refuse the head")
    b = box(rev1="## 29 Dec 10:05Z\n\nI think VERDICT a/x 1111111: APPROVE\n")
    expect(b.approved({"a/x": "1" * 40}) == {}, "inbox: an approval inside a sentence approves nothing")
    b = box(rev1="## 30 Dec 23:58Z\n\nVERDICT a/x 1111111: CHANGES NEEDED\n## 28 Dec 09:00Z\n\nx\n"
            "## 28 Dec 23:58Z\n\nVERDICT a/w 1111111: APPROVE\n",
            rev2="## 29 Dec 11:00Z\n\nVERDICT a/x 1111111: APPROVE\n")
    expect("a/x" not in b.approved({"a/x": "1" * 40}), "inbox: a heading in the future counts as now")
    jan = inbox.Inboxes({"rev1": "## 31 Dec 23:00Z\n\nVERDICT a/x 1111111: APPROVE\n"}, "rev[0-9]*",
                        dt.datetime(2027, 1, 1, 9, 0, tzinfo=dt.timezone.utc))
    expect(jan.verdicts()[0].at.year == 2026, "inbox: a December post read in January is last year's")

    def held(text: str, head: str = "## 29 Dec 11:00Z") -> list:
        b = box(rev1="## 29 Dec 10:00Z\n\nVERDICT km/a 1111111: APPROVE\nVERDICT km/b 2222222: APPROVE\n", km=f"{head}\n\n{text}\n")
        return sorted(b.held_by_lane(b.approved({"km/a": "1" * 40, "km/b": "2" * 40})))
    expect(held("Please do NOT land km/a.") == ["km/a"], "hold: the lane names the branch")
    expect(held("Please do NOT land km/a.", "## #7 29 Dec 11:00Z") == [], "hold: a post to the lane is not the lane's word")
    expect(held("Do not port km/b until km/a is on main.") == ["km/b"], "hold: not the branch it waits for")
    expect(held("NEW: km/a at 1111111\n\n## 29 Dec 10:30Z\n\nDo not land km/a.") == [], "hold: a later NEW for the branch lifts it")
    expect(held("NEW: km/c at 3333333, replaces km/a\n\n## 29 Dec 10:30Z\n\nDo not land km/a.") == ["km/a"],
           "hold: a NEW that replaces the branch does not lift it")

    vs = [inbox.Verdict("k/red", "b" * 7, False, now, "rev1", 1), inbox.Verdict("k/red", "9" * 7, True, now, "rev1", 1)]
    top = inbox.Verdict("k/top", "a" * 7, True, now, "rev1", 1)
    bases = inbox.unapproved_bases(vs, {}, inbox.Holds.read("", "", "", '{"items": []}'), set())
    expect(inbox.stacked_on(top, ["a" * 40, "b" * 40], bases, vs) == "k/red", "stack: on a refused commit")
    expect(inbox.stacked_on(top, ["a" * 40, "9" * 40, "b" * 40], bases, vs) == "", "stack: the base's approved fix is inside too")
    expect(inbox.unapproved_bases(vs, {}, inbox.Holds.read("", "", "", '{"items": []}'), {"k/red"}) == [], "stack: a landed base holds nobody")
    t = box(km="## 29 Dec 11:00Z\n\nNEW: transport km/b at 2222222, tier 1\nTitle: Title of b\n\nplease drop km/a 1111111.\n\n"
            "NEW: transport km/a at 1111111, tier 2\nTitle: Title of a\n")
    expect(t.title("km/a", "1" * 40) == "Title of a" and t.title("km/c", "3" * 40) == "", "title: the branch's own NEW block")


def case_workflow() -> None:
    import yaml
    root = HERE.parent.parent
    wf = yaml.safe_load((root / ".github/workflows/lanes-landing.yml").read_text())
    on = wf.get(True, wf.get("on"))
    expect(set(on) == {"schedule", "workflow_dispatch"},
           "workflow: schedule and dispatch only (they run main's file, never a lane branch's)")
    jobs = wf["jobs"]
    expect(list(jobs) == ["land"], "workflow: one job")
    job = jobs["land"]
    cond = str(job.get("if", ""))
    expect(cond == "${{ (vars.LANES_LANDING == 'on' || vars.LANES_LANDING == 'dry') && github.ref == 'refs/heads/main' }}",
           f"workflow: the job runs only with the switch on or dry, and only from main ({cond})")
    expect(wf.get("permissions") == {} and job.get("permissions") == {"contents": "read"},
           "workflow: no write permission for GITHUB_TOKEN; pushes use the app token")
    text = (root / ".github/workflows/lanes-landing.yml").read_text()
    runs = [s.get("run", "") for s in job["steps"]]
    expect(not any("${{" in r for r in runs), "workflow: no ${{ }} spliced into a script")
    expect(any("--live" in r for r in runs) and "LANES_LANDING: ${{ vars.LANES_LANDING }}" in text,
           "workflow: --live, with the variable passed through as the second key")
    expect(wf.get("concurrency", {}).get("cancel-in-progress") is False, "workflow: one run at a time, never cancelled")
    import re as _re
    uses = [s["uses"] for s in job["steps"] if "uses" in s]
    expect(all(_re.fullmatch(r"[\w.-]+/[\w.-]+@[0-9a-f]{40}", u) for u in uses),
           f"workflow: every action pinned to a commit sha ({uses})")
    kernel = next(s for s in job["steps"] if s.get("id") == "kernel")["with"]
    write = "${{ vars.LANES_LANDING == 'on' && 'write' || 'read' }}"
    expect(kernel.get("permission-contents") == write and kernel.get("permission-pull-requests") == write
           and not [k for k in kernel if k.startswith("permission-") and k not in
                    ("permission-contents", "permission-pull-requests")],
           "workflow: the kernel token asks for contents and pull requests, to write only with the switch on")


def main() -> int:
    with tempfile.TemporaryDirectory(prefix="lanes-landing-") as d:
        root = Path(d)
        case_config()
        case_globs()
        case_auth()
        case_flow(root)
        case_gates(root)
        case_full_and_leak(root)
        case_switch(root)
        case_other_lander(root)
        case_public_log(root)
        case_lease(root)
        case_api()
        case_inbox()
        case_workflow()
    print(f"lanes-landing selftest: {len(FAILS)} failure(s)")
    return 1 if FAILS else 0


if __name__ == "__main__":
    sys.exit(main())
