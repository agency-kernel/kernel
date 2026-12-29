#!/usr/bin/env python3
"""Self-test of the merge queue (tools/merge-queue/README.md), seconds, no network: a bare repository stands in for
GitHub and queue.py runs through the same steps the workflow runs (prepare; build + checks in another clone; land,
up to `attempts` times). Covers: a clean branch lands; a red check, a stale approval, a push during the checks, a
conflict and a skipped required check do not; the target moving is retried and then given up; tag names are
validated; placeholders are numbered at landing (deterministic, consecutive back to back, stale ones refused); and the workflow files are wired as the queue needs (generated files fresh, queue-only concurrency
groups, every called workflow builds the queue's merge). Exit 0 only if every case holds.
"""
from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
QUEUE = HERE / "queue.py"
try:
    import tomllib  # Python 3.11+
except ModuleNotFoundError:  # Python 3.9/3.10: tomli when installed
    import tomli as tomllib
CFG = tomllib.loads((HERE / "config.toml").read_text())
ALWAYS = [c["name"] for c in CFG["always_checks"]]
FAILS: list[str] = []


def sh(*args, cwd, check=True, env=None) -> subprocess.CompletedProcess:
    p = subprocess.run(list(args), cwd=cwd, capture_output=True, text=True, env={**os.environ, **(env or {})})
    if check and p.returncode != 0:
        raise RuntimeError(f"{args} in {cwd}: {p.stdout}{p.stderr}")
    return p


def expect(cond: bool, msg: str) -> None:
    print(("  ok    " if cond else "  FAIL  ") + msg)
    if not cond:
        FAILS.append(msg)


class World:
    """origin.git (the remote), dev (where people push), runner-* (fresh clones, as on Actions runners)."""

    def __init__(self, tmp: Path):
        self.tmp, self.n = tmp, 0
        self.origin = tmp / "origin.git"
        sh("git", "init", "--quiet", "--bare", "--initial-branch", CFG["target"], str(self.origin), cwd=tmp)
        self.dev = tmp / "dev"
        sh("git", "clone", "--quiet", str(self.origin), str(self.dev), cwd=tmp)
        for k, v in (("user.name", "dev"), ("user.email", "dev@example.invalid"), ("commit.gpgsign", "false"),
                     ("tag.gpgsign", "false")):
            self.git("config", k, v)
        self.git("checkout", "--quiet", "-b", CFG["target"])
        # Path check fixture: a "licences" workflow whose on.push.paths the queue must read.
        wf = self.dev / ".github/workflows"
        wf.mkdir(parents=True)
        (wf / "lic.yml").write_text('on:\n  push:\n    paths: ["deny.toml", "**/Cargo.lock", "!docs/**"]\n')
        (self.dev / "check.sh").write_text('#!/bin/sh\n! grep -rq RED --include=*.txt .\n')
        self.write("a.txt", "a\n")
        self.commit("base")
        self.git("push", "--quiet", "origin", CFG["target"])
        self.marks = tmp / "marks"  # queue.py's tested marks (MQ_MARK_DIR), one file per marked sha
        self.marks.mkdir()
        self.env = {"MQ_CONFIG": str(tmp / "config.toml"), "MQ_MARK_DIR": str(self.marks)}
        cfg = (HERE / "config.toml").read_text()
        cfg = re.sub(r'(?s)(\n# These run only when.*)?\[\[path_checks\]\].*', '[[path_checks]]\nname = "licences"\nworkflow = ".github/workflows/lic.yml"\n', cfg)
        (tmp / "config.toml").write_text(cfg)

    def git(self, *a, cwd=None, check=True):
        return sh("git", *a, cwd=cwd or self.dev, check=check)

    def write(self, name: str, text: str) -> None:
        p = self.dev / name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)

    def commit(self, msg: str) -> str:
        self.git("add", "-A")
        self.git("commit", "--quiet", "-m", msg)
        return self.git("rev-parse", "HEAD").stdout.strip()

    def remote(self, ref: str) -> str:
        p = sh("git", "rev-parse", "--verify", "--quiet", ref, cwd=self.origin, check=False)
        return p.stdout.strip()

    def branch(self, name: str, files: dict, base: str | None = None) -> str:
        self.git("checkout", "--quiet", "-B", name, base or f"origin/{CFG['target']}")
        for f, t in files.items():
            self.write(f, t)
        sha = self.commit(f"work on {name}")
        self.git("push", "--quiet", "--force", "origin", name)
        self.git("checkout", "--quiet", CFG["target"])
        return sha

    def move_target(self, label: str) -> None:
        self.git("fetch", "--quiet", "origin")
        self.git("checkout", "--quiet", "-B", CFG["target"], f"origin/{CFG['target']}")
        self.write(f"moved-{label}.txt", "x\n")
        self.commit(f"target moved {label}")
        self.git("push", "--quiet", "origin", CFG["target"])

    def runner(self) -> Path:
        self.n += 1
        r = self.tmp / f"runner-{self.n}"
        sh("git", "clone", "--quiet", str(self.origin), str(r), cwd=self.tmp)
        return r

    def queue(self, cwd: Path, *args: str, check=True, env=None) -> tuple[dict, subprocess.CompletedProcess]:
        p = sh(sys.executable, str(QUEUE), *args, cwd=cwd, check=False,
               env={**self.env, "GITHUB_OUTPUT": "", "GITHUB_STEP_SUMMARY": "", **(env or {})})
        if check and p.returncode != 0:
            raise RuntimeError(f"queue.py {args}: {p.stdout}{p.stderr}")
        kv = dict(l.split("=", 1) for l in p.stdout.splitlines() if "=" in l and not l.startswith("["))
        return kv, p

    def approve(self, branch: str) -> str:
        return sh(str(HERE / "approve.sh"), branch, cwd=self.dev, env=self.env).stdout.strip().splitlines()[-1]

    def marked(self) -> set:
        return {p.name for p in self.marks.iterdir()}

    def tag_exists(self, tag: str) -> bool:
        return bool(self.remote(f"refs/tags/{tag}"))

    def log_text(self) -> str:
        p = sh("git", "show", f"{CFG['log_branch']}:{CFG['log_file']}", cwd=self.origin, check=False)
        return p.stdout

    def run(self, tag: str, results: dict | None = None, between=None) -> list[str]:
        """The workflow's sequence for one approval. `results` overrides check results (else: ci runs check.sh
        on the merge commit, path checks pass); `between(attempt)` runs after the checks, before land."""
        outcomes = []
        for attempt in range(1, CFG["attempts"] + 1):
            prep, _ = self.queue(self.runner(), "prepare", "--tag", tag, "--root", str(self.dev))
            res = {}
            if prep["status"] == "ready":
                ci_runner = self.runner()
                _, b = self.queue(ci_runner, "build", "--base", prep["base"], "--head", prep["head"],
                                  "--branch", prep["branch"], "--expect", prep["merge"], check=False)
                ok = b.returncode == 0 and sh("sh", "check.sh", cwd=ci_runner, check=False).returncode == 0
                # The first always-check stands for the real checks (check.sh); the others pass.
                res = {c: ("success" if c != ALWAYS[0] or ok else "failure") for c in prep["required"].split(",")}
                res.update(results or {})
            if between:
                between(attempt)
            out, _ = self.queue(self.runner(), "land", "--attempt", str(attempt), "--tag", tag,
                                "--status", prep["status"], "--reason", prep["reason"], "--branch", prep["branch"],
                                "--base", prep["base"], "--head", prep["head"], "--merge", prep["merge"],
                                "--required", prep["required"],
                                "--results", ",".join(f"{k}={v}" for k, v in res.items()))
            outcomes.append(out["outcome"])
            if out["outcome"] != "main-moved":
                break
        return outcomes


def case_clean(w: World) -> None:
    print("clean branch")
    base = w.remote(CFG["target"])
    head = w.branch("feat/clean", {"b.txt": "b\n"})
    tag = w.approve("feat/clean")
    expect(tag == f"{CFG['tag_prefix']}feat/clean/{head[:CFG['short_sha_len']]}", f"approve.sh tags the remote head ({tag})")
    expect(w.run(tag) == ["landed"], "a clean approved branch lands")
    new = w.remote(CFG["target"])
    parents = sh("git", "rev-list", "--parents", "-n1", new, cwd=w.origin).stdout.split()[1:]
    expect(parents == [base, head], "the target is the merge of the old target and the approved commit")
    expect(not w.tag_exists(tag), "the landed approval's tag is deleted")
    expect("| landed |" in w.log_text(), "the log branch has a 'landed' row")
    expect(w.remote(CFG["log_branch"]) != new, "the log is written on its own branch, not on the target")
    expect(w.marked() == {new}, f"the landed merge, and only it, gets the tested mark ({sorted(w.marked())})")


def case_red(w: World) -> None:
    print("planted failing check")
    before, marks = w.remote(CFG["target"]), w.marked()
    w.branch("feat/red", {"planted.txt": "RED\n"})
    tag = w.approve("feat/red")
    got = w.run(tag)
    expect(w.marked() == marks, "a red run marks nothing")
    expect(got == ["red"], f"a red check is reported as red ({got})")
    expect(w.remote(CFG["target"]) == before, "a red branch is not merged")
    expect(not w.tag_exists(tag), "a red approval loses its tag")
    expect("| red |" in w.log_text(), "the log has a 'red' row")


def case_stale(w: World) -> None:
    print("approval on a stale sha")
    before = w.remote(CFG["target"])
    w.branch("feat/stale", {"c.txt": "c\n"})
    tag = w.approve("feat/stale")
    w.branch("feat/stale", {"c.txt": "c2\n"}, base="origin/feat/stale")  # pushed after the approval
    got = w.run(tag)
    expect(got == ["stale"], f"a push after the approval makes it stale ({got})")
    expect(w.remote(CFG["target"]) == before, "a stale approval is not merged")
    expect(not w.tag_exists(tag), "a stale approval loses its tag")


def case_push_during_checks(w: World) -> None:
    print("push to the branch while its checks run")
    before = w.remote(CFG["target"])
    w.branch("feat/late", {"d.txt": "d\n"})
    tag = w.approve("feat/late")
    got = w.run(tag, between=lambda i: w.branch("feat/late", {"d.txt": "d2\n"}, base="origin/feat/late"))
    expect(got == ["stale"], f"a push during the checks makes it stale ({got})")
    expect(w.remote(CFG["target"]) == before, "the untested new head is not merged")


def case_moved(w: World) -> None:
    print("target moves during the checks")
    w.branch("feat/moved", {"e.txt": "e\n"})
    tag = w.approve("feat/moved")
    got = w.run(tag, between=lambda i: i == 1 and w.move_target("once"))
    expect(got == ["main-moved", "landed"], f"the target moving once is retried and lands ({got})")
    files = sh("git", "ls-tree", "--name-only", CFG["target"], cwd=w.origin).stdout.split()
    expect({"e.txt", "moved-once.txt"} <= set(files), "the landed merge keeps the commit that moved the target")

    w.branch("feat/busy", {"f.txt": "f\n"})
    tag = w.approve("feat/busy")
    got = w.run(tag, between=lambda i: w.move_target(f"busy{i}"))
    want = ["main-moved"] * (CFG["attempts"] - 1) + ["gave-up"]
    expect(got == want, f"after {CFG['attempts']} attempts the queue gives up ({got})")
    expect(w.tag_exists(tag), "a given-up approval keeps its tag for the next run")
    w.git("push", "--quiet", "origin", f":refs/tags/{tag}")


def case_conflict(w: World) -> None:
    print("conflict")
    before = w.remote(CFG["target"])
    w.branch("feat/conflict", {"a.txt": "theirs\n"}, base=f"origin/{CFG['target']}~0")
    w.git("fetch", "--quiet", "origin")
    w.git("checkout", "--quiet", "-B", CFG["target"], f"origin/{CFG['target']}")
    w.write("a.txt", "ours\n")
    w.commit("target edits a.txt")
    w.git("push", "--quiet", "origin", CFG["target"])
    before = w.remote(CFG["target"])
    tag = w.approve("feat/conflict")
    expect(w.run(tag) == ["conflict"], "a conflicting branch is reported as a conflict")
    expect(w.remote(CFG["target"]) == before, "a conflicting branch is not merged")
    expect(not w.tag_exists(tag), "a conflicting approval loses its tag")


def case_required(w: World) -> None:
    print("required checks")
    w.branch("feat/skipped", {"g.txt": "g\n"})
    tag = w.approve("feat/skipped")
    before = w.remote(CFG["target"])
    for c in ALWAYS:
        got = w.run(tag, results={c: "skipped"})
        expect(got == ["incomplete"] and w.remote(CFG["target"]) == before, f"a skipped {c} is not a pass ({got})")
    w.git("push", "--quiet", "origin", f":refs/tags/{tag}")

    w.branch("feat/deny", {"deny.toml": "x\n"})
    tag = w.approve("feat/deny")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev))
    expect(prep["required"] == ",".join(ALWAYS + ["licences"]), f"a change under the path check's paths requires it ({prep['required']})")
    got = w.run(tag, results={"licences": "skipped"})
    expect(got == ["incomplete"] and w.remote(CFG["target"]) == before, f"a skipped required path check blocks ({got})")
    w.git("push", "--quiet", "origin", f":refs/tags/{tag}")

    w.branch("feat/docs", {"docs/Cargo.lock": "x\n"})
    tag = w.approve("feat/docs")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev))
    expect(prep["required"] == ",".join(ALWAYS), f"a `!` pattern excludes its paths ({prep['required']})")

    for c in ALWAYS:  # a run that left out an always-check (e.g. a workflow edited by hand) never lands
        req = ",".join(x for x in ALWAYS if x != c)
        _, p = w.queue(w.runner(), "land", "--tag", tag, "--status", "ready", "--required", req,
                       "--results", ",".join(f"{x}=success" for x in ALWAYS), check=False)
        expect(p.returncode != 0 and "refusing to land" in p.stderr, f"land refuses a run where {c} was not required")
    w.git("push", "--quiet", "origin", f":refs/tags/{tag}")


def case_build_mismatch(w: World) -> None:
    print("tested commit is the pushed commit")
    head = w.branch("feat/mm", {"h.txt": "h\n"})
    base = w.remote(CFG["target"])
    _, p = w.queue(w.runner(), "build", "--base", base, "--head", head, "--branch", "feat/mm",
                   "--expect", "0" * 40, check=False)
    expect(p.returncode != 0 and "refusing to test it" in p.stderr, "build refuses a merge other than the expected one")
    tag = w.approve("feat/mm")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev))
    time.sleep(1.1)  # another runner, later: the commit date must not come from the clock
    # ...and another machine config: this setting adds an `encoding` header to every commit it writes.
    hostile = w.tmp / "hostile.gitconfig"
    hostile.write_text("[i18n]\n\tcommitEncoding = ISO-8859-1\n")
    _, b = w.queue(w.runner(), "build", "--base", base, "--head", head, "--branch", "feat/mm", "--expect", prep["merge"],
                   check=False, env={"GIT_CONFIG_GLOBAL": str(hostile)})
    expect(b.returncode == 0, "another runner rebuilds the very same merge commit")
    w.git("push", "--quiet", "origin", f":refs/tags/{tag}")


def case_select_and_names(w: World) -> None:
    print("select and tag names")
    w.branch("feat/s1", {"s1.txt": "1\n"})
    t1 = w.approve("feat/s1")
    w.branch("feat/s2", {"s2.txt": "2\n"})
    t2 = w.approve("feat/s2")
    out, _ = w.queue(w.runner(), "select")
    expect(json.loads(out["tags"])[-2:] == [t1, t2], f"select lists every approval, oldest first ({out['tags']})")
    out, _ = w.queue(w.runner(), "select", "--tag", f"refs/tags/{t2}")
    sel = json.loads(out["tags"])
    batch, singles = sel[0].split(), sel[1:]
    expect(batch[0] == t2 and singles[0] == t2 and sorted(batch) == sorted(singles) and t1 in singles
           and len(singles) == len(set(singles)),
           f"two or more waiting: their batch first, then each alone; a pushed tag first in both ({out['tags']})")
    junk_pair = f"{t1},{t2}"  # legal as a ref name: git accepts commas
    out, _ = w.queue(w.runner(), "select", "--tag", f"refs/tags/{junk_pair}")
    sel = json.loads(out["tags"])
    expect(sel[0].split() == [t1, t2] and junk_pair in sel[1:],
           f"a junk tag next to two valid ones: the batch is the two valid ones, the junk runs alone ({out['tags']})")
    for t in (t1, t2):
        w.git("push", "--quiet", "origin", f":refs/tags/{t}")
    n, p = CFG["short_sha_len"], CFG["tag_prefix"]
    for bad in (f"{p}{CFG['target']}/{'a' * n}", f"{p}x;id/{'a' * n}", f"{p}a..b/{'a' * n}", f"{p}x$(id)/{'a' * n}",
                f"{p}feat/x/{'a' * (n - 1)}", f"{p}feat/x/{'A' * n}", f"other/feat/x/{'a' * n}"):
        out, _ = w.queue(w.runner(), "prepare", "--tag", bad, "--root", str(w.dev))
        expect(out["status"] == "invalid", f"tag {bad!r} is refused")


def parents(w: World, ref: str) -> list:
    return sh("git", "rev-list", "--parents", "-n1", ref, cwd=w.origin).stdout.split()[1:]


def drop_tags(w: World, *tags: str) -> None:
    for t in tags:
        w.git("push", "--quiet", "origin", f":refs/tags/{t}", check=False)


def case_batch(w: World) -> None:
    print("batches")
    base = w.remote(CFG["target"])
    ha = w.branch("feat/ba", {"ba.txt": "a\n"})
    hb = w.branch("feat/bb", {"bb.txt": "b\n"})
    ta, tb = w.approve("feat/ba"), w.approve("feat/bb")
    got = w.run(f"{ta} {tb}")
    expect(got == ["landed"], f"a green batch of two lands in one run ({got})")
    new = w.remote(CFG["target"])
    expect(parents(w, new) == [base, ha, hb],
           "the target gets ONE merge of the old target and every member: no untested intermediate commit")
    body = sh("git", "show", "-s", "--format=%B", new, cwd=w.origin).stdout
    expect(f"Merge feat/ba ({ha[:CFG['short_sha_len']]}) via merge queue" in body
           and f"Merge feat/bb ({hb[:CFG['short_sha_len']]}) via merge queue" in body,
           "its message names each member as its own queue merge would")
    expect(not w.tag_exists(ta) and not w.tag_exists(tb), "every landed member's tag is deleted")
    expect(new in w.marked(), "a landed batch's merge gets the tested mark")
    expect(w.log_text().count("in a batch of 2") == 2, "the log has a 'landed' row per member")
    expect(w.run(ta) == ["gone"] and w.run(tb) == ["gone"], "the same run's single entries then find nothing to do")

    print("red batch")
    before = w.remote(CFG["target"])
    w.branch("feat/bc", {"bc.txt": "c\n"})
    w.branch("feat/bd", {"bd.txt": "RED\n"})
    tc, td = w.approve("feat/bc"), w.approve("feat/bd")
    got = w.run(f"{tc} {td}")
    expect(got == ["red"], f"a batch with a red member is red ({got})")
    expect(w.remote(CFG["target"]) == before, "a red batch lands nothing")
    expect(w.tag_exists(tc) and w.tag_exists(td), "a red batch keeps every tag")
    expect("| batch-red |" in w.log_text(), "the log has one 'batch-red' row")
    expect(w.run(tc) == ["landed"] and w.run(td) == ["red"], "then each runs alone: the green one lands, the red one is red")
    expect(not w.tag_exists(td), "the red member loses its tag on its own run")

    print("batch member that conflicts, member not ready")
    w.git("fetch", "--quiet", "origin")
    w.branch("feat/be", {"same.txt": "e\n"})
    w.branch("feat/bf", {"same.txt": "f\n"})
    w.branch("feat/bg", {"bg.txt": "g\n"})
    te, tf, tg = w.approve("feat/be"), w.approve("feat/bf"), w.approve("feat/bg")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", f"{te} {tf} {tg}", "--root", str(w.dev))
    expect(prep["branch"] == "feat/be feat/bg" and tf in prep["reason"],
           f"a member that does not merge onto the batch is left to its own run ({prep['branch']}; {prep['reason']})")
    expect(w.run(f"{te} {tf} {tg}") == ["landed"], "the rest of the batch lands")
    expect(w.tag_exists(tf), "the left-out member keeps its tag")
    expect(w.run(tf) == ["conflict"], "and is reported on its own run")
    w.branch("feat/bh", {"bh.txt": "h\n"})
    th = w.approve("feat/bh")
    w.branch("feat/bh", {"bh.txt": "h2\n"}, base="origin/feat/bh")
    w.branch("feat/bi", {"bi.txt": "i\n"})
    ti = w.approve("feat/bi")
    before = w.remote(CFG["target"])
    expect(w.run(f"{th} {ti}") == ["batch-skip"], "one ready member is no batch: skipped, no checks")
    expect(w.tag_exists(th) and w.tag_exists(ti) and w.remote(CFG["target"]) == before, "a skipped batch touches nothing")
    expect(w.run(th) == ["stale"] and w.run(ti) == ["landed"], "each then runs alone")

    print("batch: path checks of every member")
    w.branch("feat/bn", {"deny.toml": "# licences\n"})
    w.branch("feat/bo", {"bo.txt": "o\n"})
    tn, to = w.approve("feat/bn"), w.approve("feat/bo")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", f"{tn} {to}", "--root", str(w.dev))
    expect("licences" in prep["required"].split(","),
           f"a batch requires the path check of a member that is not its last link ({prep['required']})")
    before = w.remote(CFG["target"])
    got = w.run(f"{tn} {to}", results={"licences": "failure"})
    expect(got == ["red"] and w.remote(CFG["target"]) == before, f"that check failing makes the batch red ({got})")
    expect(w.tag_exists(tn) and w.tag_exists(to), "and keeps both tags")
    print("batch: land refuses what was not tested")
    before = w.remote(CFG["target"])
    prep, _ = w.queue(w.runner(), "prepare", "--tag", f"{tn} {to}", "--root", str(w.dev))
    land = lambda req, merge, tag=f"{tn} {to}", p=prep: w.queue(
        w.runner(), "land", "--attempt", "1", "--tag", tag, "--status", "ready", "--reason", "",
        "--branch", p["branch"], "--base", p["base"], "--head", p["head"], "--merge", merge, "--required", req,
        "--results", ",".join(f"{c}=success" for c in req.split(",")), check=False)[1]
    p = land(ALWAYS[0], prep["merge"])
    expect(p.returncode != 0 and "not among the required checks" in p.stdout + p.stderr
           and w.remote(CFG["target"]) == before, "a batch run that did not require every always-check is refused")
    p = land(prep["required"], "0" * 40)
    expect(p.returncode != 0 and "is not the tested" in p.stdout + p.stderr and w.remote(CFG["target"]) == before,
           "a batch whose rebuilt merge is not the tested one is refused")
    sp, _ = w.queue(w.runner(), "prepare", "--tag", tn, "--root", str(w.dev))
    p = land(sp["required"], "0" * 40, tag=tn, p=sp)
    expect(p.returncode != 0 and "is not the tested" in p.stdout + p.stderr and w.remote(CFG["target"]) == before,
           "a single merge whose rebuilt merge is not the tested one is refused")
    junk = f"{CFG['tag_prefix']}x,y/{'a' * CFG['short_sha_len']}"
    out, _ = w.queue(w.runner(), "prepare", "--tag", junk, "--root", str(w.dev))
    expect(out["status"] == "invalid", f"a junk tag holding a comma is no batch: refused as invalid ({out['status']})")
    n2, p2 = CFG["short_sha_len"], CFG["tag_prefix"]
    comma_pair = f"{p2}feat/a/{'1' * n2},{p2}feat/b/{'2' * n2}"  # two valid tags joined by a comma: one ref name
    out, _ = w.queue(w.runner(), "prepare", "--tag", comma_pair, "--root", str(w.dev))
    expect(out["status"] == "invalid",
           f"a tag that is two valid tags joined by a comma is no batch: refused as invalid ({out['status']})")

    two_junk = f"{p2}x;id/{'a' * n2} {p2}a..b/{'b' * n2}"  # two words, neither a valid tag: no batch
    out, _ = w.queue(w.runner(), "prepare", "--tag", two_junk, "--root", str(w.dev))
    expect(out["status"] == "invalid",
           f"a spec of words that are not all valid tags is no batch: refused as invalid ({out['status']})")

    print("batch: target moves, member pushed during the checks")
    w.branch("feat/bj", {"bj.txt": "j\n"})
    w.branch("feat/bk", {"bk.txt": "k\n"})
    tj, tk = w.approve("feat/bj"), w.approve("feat/bk")
    got = w.run(f"{tj} {tk}", between=lambda i: i == 1 and w.move_target("batch"))
    expect(got == ["main-moved", "landed"], f"a batch whose target moved is rebuilt and lands ({got})")
    files = sh("git", "ls-tree", "--name-only", CFG["target"], cwd=w.origin).stdout.split()
    expect({"bj.txt", "bk.txt", "moved-batch.txt"} <= set(files), "the landed batch keeps the commit that moved the target")
    w.branch("feat/bl", {"bl.txt": "l\n"})
    w.branch("feat/bm", {"bm.txt": "m\n"})
    tl, tm = w.approve("feat/bl"), w.approve("feat/bm")
    before = w.remote(CFG["target"])
    got = w.run(f"{tl} {tm}", between=lambda i: w.branch("feat/bm", {"bm.txt": "m2\n"}, base="origin/feat/bm"))
    expect(got == ["batch-stale"], f"a member pushed during the batch's checks stops the batch ({got})")
    expect(w.remote(CFG["target"]) == before and w.tag_exists(tl) and w.tag_exists(tm),
           "nothing lands and every tag stays")
    expect(w.run(tl) == ["landed"] and w.run(tm) == ["stale"], "each then runs alone")
    drop_tags(w, ta, tb, tc, td, te, tf, tg, th, ti, tj, tk, tl, tm, tn, to)


# ---- lane P1: placeholders numbered at landing (renumber.py) -----------------------------------------------------

MIG = "crates/kernel/migrations/"
SURFACE = "fn a\nfn b\nfn c\nfn d\nfn e\nfn f\n"
# A file on main that names the placeholders on purpose (as the contract tools do): never rewritten.
TOOL_TEXT = "bump.py writes contracts/vnext/ and docs/contract-vnext.md; a branch adds NEXT_alpha.sql\n"


def frozen_row(v: int, files: dict) -> str:
    sys.path.insert(0, str(ROOT / "tools" / "contract"))
    import bump
    return f"  - version: {v}\n    files:\n" + "".join(f'      {f}: "{bump.digest(t)}"\n' for f, t in files.items())


def contract_files(surface: str) -> dict:
    return {"surface.txt": surface, "http.json": "{}\n", "http-modules.json": "{}\n"}


def show(w: World, path: str, ref: str = None) -> str:
    p = sh("git", "show", f"{ref or CFG['target']}:{path}", cwd=w.origin, check=False)
    return p.stdout if p.returncode == 0 else ""


def tree_names(w: World, ref: str = None) -> list:
    return sh("git", "ls-tree", "-r", "--name-only", ref or CFG["target"], cwd=w.origin).stdout.split()


def setup_numbering(w: World) -> None:
    """Main gets a kernel-like layout: one numbered migration, the placement upgrade, the lock, the tenant schema's
    header and contract v1 (frozen, with its document)."""
    w.git("fetch", "--quiet", "origin")
    w.git("checkout", "--quiet", "-B", CFG["target"], f"origin/{CFG['target']}")
    w.write(MIG + "0001_kernel.sql", "CREATE TABLE k ();\n")
    w.write(MIG + "9999_placement_schemas.sql", "SELECT 1;\n")
    w.write("crates/kernel/generated/migrations.lock", "# lock\n0001_kernel.sql 00\n")
    w.write("crates/kernel/generated/tenant_tables.sql",
            "-- GENERATED\n-- Newest migration when written: 0001_kernel.sql\n\nCREATE TABLE k ();\n")
    for f, t in contract_files(SURFACE).items():
        w.write(f"contracts/v1/{f}", t)
    w.write("contracts/frozen.yaml", "format: contracts/1\nversions:\n" + frozen_row(1, contract_files(SURFACE)))
    w.write("docs/contract-v1.md", "# Contract v1\n")
    w.write("tools/names.md", TOOL_TEXT)
    w.commit("kernel layout")
    w.git("push", "--quiet", "origin", CFG["target"])


def placeholder_branch(w: World, name: str, slug: str, sql: str, surface: str | None = None,
                       was: str | None = None) -> str:
    files = {MIG + f"NEXT_{slug}.sql": sql, f"docs/{name.replace('/', '-')}.md": f"See NEXT_{slug}.sql.\n"}
    if surface is not None:
        files.update({f"contracts/vnext/{f}": t for f, t in contract_files(surface).items()})
        files["docs/contract-vnext.md"] = f"# Contract vnext\n\n{slug}: see contracts/vnext/surface.txt.\n"
        if was is not None:  # as tools/contract/bump.py writes it: the diff from the branch's own base version
            import bump
            files["docs/contract-vnext.md"] = bump.with_diff(files["docs/contract-vnext.md"], bump.diff_section(
                "v2", "vnext", contract_files(was), contract_files(surface)))
    return w.branch(name, files)


def case_numbering(w: World) -> None:
    print("placeholders numbered at landing (lane P1)")
    import hashlib
    setup_numbering(w)
    # Deterministic: two runners build the same numbered merge; the checks run on it (build --expect) and it lands.
    placeholder_branch(w, "feat/alpha", "alpha", "CREATE TABLE alpha ();\n", SURFACE.replace("fn b", "fn b2"))
    tag = w.approve("feat/alpha")
    preps = [w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev))[0] for _ in range(2)]
    expect(preps[0]["status"] == "ready" and preps[0]["merge"] == preps[1]["merge"],
           f"the numbered merge is the same on two runners ({preps[0]['merge'][:12]}, {preps[1]['merge'][:12]})")
    expect(w.run(tag) == ["landed"], "a branch with placeholders lands")
    names = tree_names(w)
    expect(MIG + "0002_alpha.sql" in names and not any("NEXT_" in n or "vnext" in n for n in names),
           "NEXT_alpha.sql landed as 0002_alpha.sql, contracts/vnext as v2, no placeholder left on main")
    lock = show(w, "crates/kernel/generated/migrations.lock")
    want = f"0002_alpha.sql {hashlib.sha256('CREATE TABLE alpha ();' .encode() + bytes([10])).hexdigest()}\n"
    expect(lock == "# lock\n0001_kernel.sql 00\n" + want, f"the lock keeps main's lines and gains 0002's ({lock!r})")
    expect("Newest migration when written: 0002_alpha.sql" in show(w, "crates/kernel/generated/tenant_tables.sql"),
           "the tenant schema's header names the new migration")
    expect(show(w, "docs/feat-alpha.md") == "See 0002_alpha.sql.\n", "a file naming the placeholder names the number")
    frozen = show(w, "contracts/frozen.yaml")
    v2 = contract_files(SURFACE.replace("fn b", "fn b2"))
    expect(frozen.endswith(frozen_row(2, v2)) and show(w, "contracts/v2/surface.txt") == v2["surface.txt"],
           "contracts/vnext is frozen as v2 with its row")
    expect(show(w, "docs/contract-v2.md") == "# Contract v2\n\nalpha: see contracts/v2/surface.txt.\n",
           "docs/contract-vnext.md becomes docs/contract-v2.md, its title and paths numbered")
    expect(show(w, "tools/names.md") == TOOL_TEXT, "a file the branch did not change is never rewritten")
    msg = sh("git", "log", "-1", "--format=%B", CFG["target"], cwd=w.origin).stdout
    expect("NEXT_alpha.sql -> 0002_alpha.sql" in msg and "contracts/vnext -> v2" in msg,
           "the merge message says what the queue numbered")
    parents = sh("git", "rev-list", "--parents", "-n1", CFG["target"], cwd=w.origin).stdout.split()[1:]
    expect(len(parents) == 2, "the numbered merge is still a merge: its first parent is the base (GO2's base check)")

    # Back to back: two branches from the same main, each with a placeholder and a contract change; the second
    # lands after the first and takes the next number; its contract is merged with the version the first froze.
    base_surface = show(w, "contracts/v2/surface.txt")
    placeholder_branch(w, "feat/beta", "beta", "CREATE TABLE beta ();\n", base_surface.replace("fn d", "fn d2"))
    placeholder_branch(w, "feat/gamma", "gamma", "CREATE TABLE gamma ();\n", base_surface.replace("fn f", "fn f2"),
                       base_surface)
    t_beta, t_gamma = w.approve("feat/beta"), w.approve("feat/gamma")
    expect(w.run(t_beta) == ["landed"] and w.run(t_gamma) == ["landed"], "two placeholder branches land back to back")
    names = tree_names(w)
    expect({MIG + "0003_beta.sql", MIG + "0004_gamma.sql"} <= set(names), "they take consecutive numbers 0003, 0004")
    lock = show(w, "crates/kernel/generated/migrations.lock").splitlines()
    expect([l.split()[0] for l in lock[1:]] == ["0001_kernel.sql", "0002_alpha.sql", "0003_beta.sql", "0004_gamma.sql"],
           "the lock is appended in landing order")
    v4 = show(w, "contracts/v4/surface.txt")
    expect("fn d2" in v4 and "fn f2" in v4 and "fn b2" in v4, f"the second branch's v4 carries v3's change too ({v4!r})")
    doc = show(w, "docs/contract-v4.md")
    expect(doc.startswith("# Contract v4\n\ngamma: see contracts/v4/surface.txt.\n")
           and "## Contract diff: v3 to v4" in doc and "vnext" not in doc and "v2" not in doc
           and "+fn f2" in doc and "fn d2" not in doc,
           f"its diff is written again from v3, the version it lands on: only its own change ({doc!r})")
    expect("Contract diff" not in show(w, "docs/contract-v3.md"), "a document without the section lands without one")
    expect(show(w, "contracts/frozen.yaml").count("  - version:") == 4, "versions 1 to 4, one row each")

    # Stale placeholders are refused: a slug that landed, and a text that landed under another slug.
    before = w.remote(CFG["target"])
    for name, slug, sql, why in (("feat/again", "alpha", "CREATE TABLE alpha2 ();\n", "0002_alpha.sql already landed"),
                                 ("feat/copy", "copy", "CREATE TABLE beta ();\n", "landed as 0003_beta.sql")):
        placeholder_branch(w, name, slug, sql)
        tag = w.approve(name)
        prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev), check=False)
        expect(prep.get("status") == "unnumbered" and why in prep.get("reason", ""),
               f"{name}: a stale placeholder is refused ({prep.get('reason')})")
        expect(w.run(tag) == ["unnumbered"] and w.remote(CFG["target"]) == before and not w.tag_exists(tag),
               f"{name}: not merged, its tag deleted")
    # A contract change both main and the branch made to the same lines is refused, not guessed.
    # (based on main before gamma landed: v3; gamma's v4 changed `fn f`, so does this branch)
    stale_base = show(w, "contracts/v3/surface.txt")
    w.git("fetch", "--quiet", "origin")
    w.branch("feat/clash", {"contracts/vnext/surface.txt": stale_base.replace("fn f", "fn f3"),
                            "contracts/vnext/http.json": "{}\n", "contracts/vnext/http-modules.json": "{}\n",
                            "docs/contract-vnext.md": "# Contract vnext\n"}, base=f"origin/{CFG['target']}^1")
    tag = w.approve("feat/clash")
    expect(w.run(tag) == ["unnumbered"] and w.remote(CFG["target"]) == before,
           "a contract file changed by both main and the branch is refused")
    # A malformed placeholder name is refused, not numbered.
    w.branch("feat/shout", {MIG + "NEXT_Shout.sql": "SELECT 3;\n"})
    expect(w.run(w.approve("feat/shout")) == ["unnumbered"], "a malformed placeholder name (NEXT_Shout.sql) is refused")
    # Half a contract version (vnext files without their document) is refused.
    w.branch("feat/half", {f"contracts/vnext/{f}": t for f, t in contract_files("x\n").items()})
    tag = w.approve("feat/half")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev), check=False)
    expect(prep.get("status") == "unnumbered" and "go together" in prep.get("reason", ""),
           "contracts/vnext without docs/contract-vnext.md is refused")
    expect(w.run(tag) == ["unnumbered"], "feat/half: not merged")

    # Files the numbering must not damage: a binary file and a CRLF text file naming the placeholder, a CRLF migration.
    sql = b"CREATE TABLE delta ();\r\n"
    blob = b"\xff\xfe NEXT_delta.sql \x00"
    w.git("fetch", "--quiet", "origin")
    w.git("checkout", "--quiet", "-B", "feat/delta", f"origin/{CFG['target']}")
    for f, data in ((MIG + "NEXT_delta.sql", sql), ("docs/delta.bin", blob), ("docs/delta.md", b"See NEXT_delta.sql.\r\n")):
        (w.dev / f).parent.mkdir(parents=True, exist_ok=True)
        (w.dev / f).write_bytes(data)
    w.commit("delta")
    w.git("push", "--quiet", "--force", "origin", "feat/delta")
    w.git("checkout", "--quiet", CFG["target"])
    expect(w.run(w.approve("feat/delta")) == ["landed"], "a branch with a binary file and CRLF text lands")
    raw = lambda path: sh("git", "cat-file", "blob", f"{CFG['target']}:{path}", cwd=w.origin).stdout
    rawb = lambda path: subprocess.run(["git", "cat-file", "blob", f"{CFG['target']}:{path}"], cwd=w.origin,
                                       capture_output=True).stdout
    expect(rawb("docs/delta.bin") == blob, "a binary file naming the placeholder is left as it is")
    expect(rawb("docs/delta.md") == b"See 0005_delta.sql.\r\n", "a CRLF text file is rewritten, its CRLF kept")
    expect(rawb(MIG + "0005_delta.sql") == sql, "the migration's bytes are kept (CRLF included)")
    import hashlib
    expect(f"0005_delta.sql {hashlib.sha256(sql).hexdigest()}" in raw("crates/kernel/generated/migrations.lock"),
           "the lock line is the checksum of the migration's bytes")

    # Contract versions only whole: a missing vnext file, and a v<n+1> that exists without a row, are refused.
    whole = {f"contracts/vnext/{f}": t for f, t in contract_files(SURFACE).items()}
    whole["docs/contract-vnext.md"] = "# Contract vnext\n"
    for name, files, why in (
            ("feat/two-files", {k: v for k, v in whole.items() if not k.endswith("http.json")}, "vnext/http.json is missing (tools/contract/bump.py writes every file)"),
            ("feat/v5", {**whole, "contracts/v5/surface.txt": "x\n"}, "contracts/v5 exists already")):
        w.branch(name, files)
        tag = w.approve(name)
        prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev), check=False)
        expect(prep.get("status") == "unnumbered" and why in prep.get("reason", ""),
               f"{name}: refused ({prep.get('reason')})")
        w.run(tag)

    # The last wall: whatever a numbering step missed, no placeholder is left in the tree that lands.
    sys.path.insert(0, str(HERE))
    import renumber as rn
    w.branch("feat/missed", whole)
    base, head = w.remote(CFG["target"]), w.remote("refs/heads/feat/missed")
    with tempfile.TemporaryDirectory() as d:
        r = Path(d) / "r"
        sh("git", "clone", "--quiet", str(w.origin), str(r), cwd=w.tmp)
        sh("git", "fetch", "--quiet", "origin", head, cwd=r)
        merged = sh("git", "merge-tree", "--write-tree", base, head, cwd=r).stdout.split()[0]
        here, real = os.getcwd(), rn._contracts
        os.chdir(r)
        rn._contracts = lambda t, b: []  # a numbering step that forgets the contract
        try:
            rn.renumber(merged, base, head)
            left = ""
        except rn.Refused as e:
            left = str(e)
        finally:
            rn._contracts = real
            os.chdir(here)
        expect("a placeholder is left after numbering" in left, f"a placeholder left after numbering is refused ({left})")

    # A placeholder on main itself (pushed around the queue) stops every landing that still has it, tag kept; the
    # branch that renames it lands, then the waiting approval does.
    w.git("fetch", "--quiet", "origin")
    w.git("checkout", "--quiet", "-B", CFG["target"], f"origin/{CFG['target']}")
    w.write(MIG + "NEXT_bypass.sql", "SELECT 2;\n")
    w.commit("a placeholder pushed to main")
    w.git("push", "--quiet", "origin", CFG["target"])
    w.branch("feat/after", {"g.txt": "g\n"})
    tag = w.approve("feat/after")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev))
    expect(prep["status"] == "main-placeholder" and "main has a placeholder" in prep["reason"],
           f"a placeholder on main is refused ({prep['reason']})")
    expect(w.run(tag) == ["main-placeholder"] and w.tag_exists(tag), "the approval keeps its tag while main is broken")
    w.git("checkout", "--quiet", "-B", "fix/bypass", f"origin/{CFG['target']}")
    w.git("mv", MIG + "NEXT_bypass.sql", MIG + "0006_bypass.sql")
    w.commit("number the placeholder that reached main")
    w.git("push", "--quiet", "--force", "origin", "fix/bypass")
    w.git("checkout", "--quiet", CFG["target"])
    expect(w.run(w.approve("fix/bypass")) == ["landed"], "the branch that renames main's placeholder lands")
    expect(w.run(tag) == ["landed"], "then the waiting approval lands")

    # Numbers are the queue's: a numbered migration a branch adds is refused, placeholders or not.
    before = w.remote(CFG["target"])
    for name, files in (("feat/hand", {MIG + "0007_hand.sql": "CREATE TABLE hand ();\n"}),
                        ("feat/hand-mixed", {MIG + "0007_hand.sql": "CREATE TABLE hand ();\n",
                                             MIG + "NEXT_mixed.sql": "CREATE TABLE mixed ();\n"})):
        w.branch(name, files)
        tag = w.approve(name)
        prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev), check=False)
        expect(prep.get("status") == "unnumbered" and "0007_hand.sql is numbered by hand" in prep.get("reason", ""),
               f"{name}: a numbered migration a branch adds is refused ({prep.get('reason')})")
        expect(w.run(tag) == ["unnumbered"] and w.remote(CFG["target"]) == before, f"{name}: not merged")

    # A placeholder keeps its file mode when it is numbered.
    w.git("fetch", "--quiet", "origin")
    w.git("checkout", "--quiet", "-B", "feat/exec", f"origin/{CFG['target']}")
    w.write(MIG + "NEXT_exec.sql", "SELECT 7;\n")
    (w.dev / MIG / "NEXT_exec.sql").chmod(0o755)
    w.git("add", MIG + "NEXT_exec.sql")
    w.git("commit", "--quiet", "-m", "exec")
    w.git("push", "--quiet", "--force", "origin", "feat/exec")
    w.git("checkout", "--quiet", CFG["target"])
    expect(w.run(w.approve("feat/exec")) == ["landed"], "feat/exec lands")
    mode = sh("git", "ls-tree", CFG["target"], MIG + "0007_exec.sql", cwd=w.origin).stdout.split()[:1]
    expect(mode == ["100755"], f"a placeholder keeps its exec mode when it is numbered ({mode})")

    # A file under contracts/vnext that is not a contract file is refused, never dropped.
    w.branch("feat/extra", {**whole, "contracts/vnext/notes.txt": "x\n"})
    tag = w.approve("feat/extra")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev), check=False)
    expect(prep.get("status") == "unnumbered" and "contracts/vnext/notes.txt is not a contract file"
           in prep.get("reason", ""), f"an extra file under contracts/vnext is refused ({prep.get('reason')})")
    w.run(tag)

    # A three-way merged contract file keeps its CRLF line endings.
    merged3 = rn._merge3(b"a\r\nb\r\nc\r\n", b"A\r\nb\r\nc\r\n", b"a\r\nb\r\nC\r\n", "crlf")
    expect(merged3 == b"A\r\nb\r\nC\r\n", f"a three-way merged contract file keeps CRLF ({merged3!r})")

    # The numbers stop below 9999 (the placement upgrade's): main's newest at 9998 leaves no room.
    w.git("fetch", "--quiet", "origin")
    w.git("checkout", "--quiet", "-B", CFG["target"], f"origin/{CFG['target']}")
    w.write(MIG + "9998_late.sql", "SELECT 8;\n")
    w.commit("a migration numbered 9998 pushed to main")
    w.git("push", "--quiet", "origin", CFG["target"])
    before = w.remote(CFG["target"])
    placeholder_branch(w, "feat/full", "full", "CREATE TABLE full_ ();\n")
    tag = w.approve("feat/full")
    prep, _ = w.queue(w.runner(), "prepare", "--tag", tag, "--root", str(w.dev), check=False)
    expect(prep.get("status") == "unnumbered" and "would take 9999" in prep.get("reason", ""),
           f"a placeholder that would take 9999 is refused ({prep.get('reason')})")
    expect(w.run(tag) == ["unnumbered"] and w.remote(CFG["target"]) == before, "feat/full: not merged")

def unqueued(workflows: dict, cfg: dict) -> list[str]:
    """Problems with workflows the queue might skip: `workflows` maps a path to its parsed YAML. A workflow with push
    or pull_request triggers must be a queue check or a `not_queued` entry with a reason; an entry must name a
    workflow that exists and still has such triggers (finding C128)."""
    checks = {c["workflow"] for c in cfg.get("always_checks", []) + cfg.get("path_checks", [])}
    skipped = {e.get("workflow"): e.get("reason", "") for e in cfg.get("not_queued", [])}
    out = []
    triggered = set()
    for wf, doc in sorted(workflows.items()):
        on = (doc or {}).get("on", (doc or {}).get(True)) or {}
        if isinstance(on, str):
            on = {on: None}
        elif isinstance(on, list):
            on = {k: None for k in on}
        if not ({"push", "pull_request"} & set(on)):
            continue
        triggered.add(wf)
        if wf not in checks and wf not in skipped:
            out.append(f"{wf} runs on push or pull_request but the queue never runs it: add it to path_checks "
                       f"(workflow_call + merge checkout) or to not_queued with a reason")
    for wf, reason in sorted(skipped.items()):
        if not str(reason).strip():
            out.append(f"not_queued {wf}: no reason")
        if wf not in triggered:
            out.append(f"not_queued {wf}: no such workflow with push or pull_request triggers")
        if wf in checks:
            out.append(f"not_queued {wf}: also a queue check")
    return out


def check_unqueued_planted() -> None:
    cfg = {"always_checks": [{"workflow": "a.yml"}], "path_checks": [{"workflow": "b.yml"}],
           "not_queued": [{"workflow": "c.yml", "reason": "manual"}, {"workflow": "gone.yml", "reason": "x"},
                          {"workflow": "e.yml", "reason": " "}]}
    docs = {"a.yml": {True: {"push": None}}, "b.yml": {"on": {"pull_request": {"paths": ["x/**"]}}},
            "c.yml": {True: ["push"]}, "d.yml": {True: "pull_request"}, "e.yml": {True: {"push": None}},
            "f.yml": {True: {"workflow_call": None, "schedule": None}},
            "g.yml": {True: {"schedule": [{"cron": "41 * * * *"}], "workflow_dispatch": None}}}
    found = unqueued(docs, cfg)
    expect(any(p.startswith("d.yml ") for p in found), "a new triggered workflow outside the queue is reported")
    expect(any("gone.yml" in p for p in found), "a stale not_queued entry is reported")
    expect(any("e.yml: no reason" in p for p in found), "a not_queued entry without a reason is reported")
    expect(not any(p.startswith(("a.yml", "b.yml", "c.yml", "f.yml", "g.yml")) for p in found),
           f"queue checks, listed and untriggered (schedule/dispatch only) workflows pass ({found})")


def spliced(doc: dict) -> list[str]:
    """Steps whose `run:` splices a `${{ }}` expression: values must reach scripts through env, never the script text."""
    return [f"{jn}/{s.get('name', i)}" for jn, j in (doc.get("jobs") or {}).items()
            for i, s in enumerate(j.get("steps", [])) if "${{" in str(s.get("run", ""))]


def check_spliced_planted() -> None:
    import yaml

    planted = yaml.safe_load('jobs:\n  j:\n    steps:\n      - name: bad\n        run: echo ${{ github.head_ref }}\n')
    clean = yaml.safe_load('jobs:\n  j:\n    steps:\n      - name: ok\n        env: { REF: "${{ github.head_ref }}" }\n'
                           '        run: echo "$REF"\n')
    expect(spliced(planted) == ["j/bad"], "a spliced github.head_ref in run: is reported")
    expect(not spliced(clean), "a value passed through env is not reported")


def check_pr_closed(doc: dict) -> None:
    j = doc["jobs"]["cancel"]
    on = doc.get("on", doc.get(True))
    expect(on == {"pull_request": {"types": ["closed"]}}, "pr-closed.yml: runs only when a pull request closes")
    expect(doc.get("permissions") == {"actions": "write", "contents": "none"}, "pr-closed.yml: actions: write only")
    expect(len(doc["jobs"]) == 1 and "permissions" not in j, "pr-closed.yml: one job, no wider permissions")
    expect(j.get("runs-on") == "ubuntu-latest", "pr-closed.yml: runs GitHub-hosted (never self-hosted: public repository)")
    expect(j.get("timeout-minutes") == 5, "pr-closed.yml: timeout-minutes is 5")
    expect("github.repository" in str(j.get("if", "")) and "head.repo" in str(j.get("if", "")),
           "pr-closed.yml: fork pull requests are skipped")
    expect(not any("uses" in s for s in j["steps"]), "pr-closed.yml: no checkout or other actions")
    expect(not spliced(doc), f"pr-closed.yml: values reach scripts via env, never spliced ({spliced(doc)})")


def check_workflows() -> None:
    import yaml

    print("workflow coverage")
    check_unqueued_planted()
    check_spliced_planted()
    docs = {f".github/workflows/{p.name}": yaml.safe_load(p.read_text())
            for p in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    for problem in unqueued(docs, CFG):
        expect(False, problem)
    # The watchdog tests no code: it must stay schedule/dispatch only, so the queue rightly never runs it.
    wd = docs.get(".github/workflows/watchdog.yml") or {}
    wd_on = set(wd.get("on", wd.get(True)) or {})
    expect(wd_on == {"schedule", "workflow_dispatch"}, f"watchdog.yml runs on schedule and dispatch only ({sorted(wd_on)})")

    print("workflow wiring")
    p = sh(sys.executable, str(HERE / "gen_workflow.py"), "--check", cwd=ROOT, check=False)
    expect(p.returncode == 0, "generated queue workflows are up to date " + p.stdout.strip())
    approval = yaml.safe_load((ROOT / ".github/workflows/merge-queue-approval.yml").read_text())
    called = {j["uses"].removeprefix("./") for j in approval["jobs"].values() if "uses" in j}
    for c in CFG["always_checks"] + CFG["path_checks"]:
        expect(c["workflow"] in called, f"the queue calls {c['workflow']}")
    for wf in sorted(called):
        text = (ROOT / wf).read_text()
        doc = yaml.safe_load(text)
        on = doc.get("on", doc.get(True))
        expect("workflow_call" in on and {"base", "head", "branch", "merge_sha"} <= set(on["workflow_call"]["inputs"]),
               f"{wf} can be called with the queue's merge")
        # A job that checks out code must check out the queue's merge commit. A job with no checkout (ci.yml's
        # `select`, which only picks a runner) reads no code, so it cannot test the wrong commit.
        jobs = [j for j in doc["jobs"].values()
                if any(str(s.get("uses", "")).startswith("actions/checkout") for s in j.get("steps", []))]
        expect(jobs and all(any(s.get("uses") == "./.github/actions/merge-queue-merge" for s in j.get("steps", []))
                            for j in jobs),
               f"every job of {wf} that checks out code checks out the queue's merge commit")
        # A called workflow sees the caller's github.ref (refs/heads/<target> on a scheduled run): a group built
        # from it alone would cancel the target's own run, or be cancelled by it.
        group = str((doc.get("concurrency") or {}).get("group", ""))
        expect("github.ref" not in group or "inputs.merge_sha" in group,
               f"{wf}: concurrency group separates queue runs ({group})")
    check_pr_closed(yaml.safe_load((ROOT / ".github/workflows/pr-closed.yml").read_text()))
    # Every queue job runs GitHub-hosted on gen_workflow.RUNS_ON: the repository is public (hosted minutes are free) and
    # land jobs hold a write token, so never a self-hosted runner (lesson proc-sh-1, replacing mq-runner-1).
    for name in ("merge-queue.yml", "merge-queue-approval.yml"):
        doc = yaml.safe_load((ROOT / ".github/workflows" / name).read_text())
        sys.path.insert(0, str(ROOT / "tools/merge-queue"))
        from gen_workflow import RUNS_ON
        hosted = [k for k, j in doc["jobs"].items() if "runs-on" in j and j["runs-on"] != RUNS_ON]
        expect(not hosted and RUNS_ON == "ubuntu-24.04",
               f"{name}: every job runs on the GitHub-hosted {RUNS_ON} ({hosted})")
    for name in ("merge-queue.yml", "merge-queue-approval.yml"):
        doc = yaml.safe_load((ROOT / ".github/workflows" / name).read_text())
        expect(doc.get("permissions") == {"contents": "read"}, f"{name}: read-only by default")
        for jn, j in doc["jobs"].items():
            if (j.get("permissions") or {}).get("contents") == "write":
                expect(jn.startswith("land-") or (name == "merge-queue.yml" and jn == "approval"),
                       f"{name}: only land jobs (and their caller) may write ({jn})")
        expect(not spliced(doc), f"{name}: values reach scripts via env, never spliced ({spliced(doc)})")


def check_python_pick() -> None:
    """approve.sh runs queue.py with python3 3.9+ (queue.py needs no tomllib): fake interpreters on a PATH of their own
    stand in for a machine's. A too-old python3 must stop with the fix, never silently (lesson mq-py-1)."""
    print("approve.sh Python")
    bash = shutil.which("bash")
    with tempfile.TemporaryDirectory() as d:
        root = Path(d)

        def run(fakes: dict, *args: str) -> subprocess.CompletedProcess:
            bin_ = root / f"bin{len(list(root.iterdir()))}"
            bin_.mkdir()
            log = bin_ / "calls.log"
            for name, new in fakes.items():
                # A new enough fake passes the probe and logs how it was called; an old one fails the probe and
                # reports 3.8.10 when asked for its version.
                body = (f'echo "{name} $*" >> "{log}"; exit 0' if new else
                        'case "$*" in *platform*) echo 3.8.10; exit 0;; esac; exit 1')
                (bin_ / name).write_text(f"#!/bin/sh\n{body}\n")
                (bin_ / name).chmod(0o755)
            p = subprocess.run([bash, str(HERE / "approve.sh"), *args], capture_output=True, text=True,
                               env={"PATH": str(bin_), "HOME": d})
            p.calls = log.read_text() if log.exists() else ""
            return p

        p = run({"python3": False}, "--which-python")
        expect(p.returncode == 69 and "3.9" in p.stderr and "found: python3 3.8.10" in p.stderr,
               f"a too-old python3 stops with the fix named ({p.returncode}: {p.stderr.strip()[:120]})")
        p = run({}, "--which-python")
        expect(p.returncode == 69 and "found: none" in p.stderr, "no Python at all stops with the fix named")
        p = run({"python3": True}, "--which-python")
        expect(p.returncode == 0 and p.stdout.strip() == "python3", f"python3 3.9+ is used ({p.stdout.strip()!r})")
        p = run({"python3": True}, "feat/x")
        expect(p.returncode == 0 and f"python3 {HERE / 'queue.py'} approve feat/x" in p.calls,
               f"python3 runs queue.py approve <branch> ({p.calls.strip()!r})")


def check_toml_reader() -> None:
    """queue.py's own reader (no tomllib, no tomli: Python 3.9) reads config.toml exactly as tomllib does."""
    print("queue.py TOML reader")
    import importlib.util
    spec = importlib.util.spec_from_file_location("mq_queue", QUEUE)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    blocked = {"tomllib": None, "tomli": None}
    saved = {k: sys.modules.get(k) for k in blocked}
    sys.modules.update(blocked)  # a None entry makes `import x` raise ModuleNotFoundError
    try:
        own = mod.loads_toml((HERE / "config.toml").read_text())
        try:
            mod.loads_toml('x = [1, 2]\n')
            refused = False
        except mod.QueueError:
            refused = True
    finally:
        for k, v in saved.items():
            if v is None:
                sys.modules.pop(k, None)
            else:
                sys.modules[k] = v
    expect(own == CFG, "the fallback reader reads config.toml as tomllib does")
    expect(refused, "a value the fallback reader does not know is refused, not misread")


def pr_checkout(w: World, n: int, branch: str) -> Path:
    """GitHub's merge ref for a pull request (main + branch, an ordinary merge commit) and a runner's shallow
    checkout of it, as actions/checkout leaves it (fetch-depth 2)."""
    w.git("fetch", "--quiet", "origin")
    w.git("checkout", "--quiet", "--detach", f"origin/{CFG['target']}")
    w.git("merge", "--quiet", "--no-ff", "--no-edit", f"origin/{branch}")
    w.git("push", "--quiet", "origin", f"HEAD:refs/pull/{n}/merge")
    w.git("checkout", "--quiet", CFG["target"])
    r = w.tmp / f"runner-pr-{n}"
    sh("git", "clone", "--quiet", "--depth", "1", f"file://{w.origin}", str(r), cwd=w.tmp)
    sh("git", "fetch", "--quiet", "--depth", "2", "origin", f"refs/pull/{n}/merge", cwd=r)
    sh("git", "checkout", "--quiet", "--detach", "FETCH_HEAD", cwd=r)
    return r


def case_native(w: World) -> None:
    """GitHub's native queue (README "Native queue"): native.py's group, gate and route on a merge group commit."""
    print("native queue")
    native = lambda *a, env=None: sh(sys.executable, str(HERE / "native.py"), *a, cwd=w.dev, check=False,
                                     env={**w.env, "GITHUB_OUTPUT": "", **(env or {})})
    outs = lambda p: dict(l.split("=", 1) for l in p.stdout.splitlines() if "=" in l and not l.startswith("["))

    def group(branch: str, files: dict) -> tuple[str, str, dict]:
        head = w.branch(branch, files)
        base = w.remote(CFG["target"])
        w.git("fetch", "--quiet", "origin")
        w.git("checkout", "--quiet", "--detach", base)
        w.git("merge", "--quiet", "--no-ff", "-m", f"merge group {branch}", head)  # GitHub's group commit
        p = native("group", "--base", base, "--root", str(w.dev))
        merge = w.git("rev-parse", "HEAD").stdout.strip()
        w.git("checkout", "--quiet", CFG["target"])
        return head, merge, {**outs(p), "rc": str(p.returncode)}

    head, _, o = group("feat/nq-plain", {"nq.txt": "x\n"})
    expect(o.get("status") == "ready" and o.get("required") == ",".join(ALWAYS) and o.get("check_licences") == "false"
           and all(o.get(f"check_{c}") == "true" for c in ALWAYS),
           f"group: a plain change is ready with the always-checks only ({o})")
    _, _, o = group("feat/nq-deny", {"deny.toml": "z\n"})
    expect(o.get("check_licences") == "true" and o.get("required") == ",".join(ALWAYS + ["licences"]),
           f"group: a change under a path check's paths runs it, as in the tag queue ({o})")
    mig = "crates/kernel/migrations/NEXT_nq.sql"
    phead, _, o = group("feat/nq-next", {mig: "select 1;\n"})
    expect(o.get("status") == "placeholders" and mig in o.get("reason", ""),
           f"group: a placeholder in the group is refused (only the tag queue numbers it) ({o})")

    def gate(event: str, status: str, required: str, results: str) -> int:
        return native("gate", "--event", event, "--status", status, "--required", required, "--results", results).returncode
    every = ",".join(ALWAYS)
    green = ",".join(f"{c}=success" for c in ALWAYS) + ",licences=skipped"
    expect(gate("merge_group", "ready", every, green) == 0, "gate: every required check green passes")
    expect(gate("pull_request", "", "", "") == 0, "gate: a pull request's gate passes (the group run decides)")
    for what, args in [("a failed required check", ("ready", every, green.replace("=success", "=failure", 1))),
                       ("a skipped required check", ("ready", every + ",licences", green)),
                       ("a placeholder group", ("placeholders", every, green)),
                       ("a failed prepare (no status)", ("", "", "")),
                       ("an always-check left out of required", ("ready", ALWAYS[1], green))]:
        expect(gate("merge_group", *args) == 1, f"gate: {what} fails the group")

    route = lambda h, on: native("route", "--head", h, env={"MQ_NATIVE": "true"} if on else {"MQ_NATIVE": ""})
    expect(outs(route(head, False)).get("route") == "tags", "route: switch off: every branch takes the tag queue")
    expect(outs(route(head, True)).get("route") == "native", "route: switch on, no placeholder: the native queue")
    r = outs(route(phead, True))
    expect(r.get("route") == "tags" and "NEXT_nq.sql" in r.get("why", ""),
           f"route: a placeholder takes the tag queue, which numbers it ({r})")
    check_native_workflow()


def check_native_workflow() -> None:
    print("native queue workflow")
    import yaml
    doc = yaml.safe_load((ROOT / ".github/workflows/native-queue.yml").read_text())
    on, jobs = doc.get("on", doc.get(True)), doc["jobs"]
    every = [c["name"] for c in CFG["always_checks"] + CFG["path_checks"]]
    expect(set(on) == {"merge_group", "pull_request"}, f"native-queue.yml runs on merge groups and pull requests ({set(on)})")
    expect(jobs["prepare"].get("if") == "github.event_name == 'merge_group'"
           and "native.py group" in jobs["prepare"]["steps"][-1]["run"], "prepare runs native.py group on a merge group only")
    gate = jobs.get("queue-gate", {})
    expect(set(gate.get("needs", [])) == {"prepare", *every} and gate.get("if") == "${{ always() }}"
           and "native.py gate" in gate["steps"][-1]["run"],
           "queue-gate needs prepare and every check, always runs, and decides with native.py gate")
    expect(all(jobs[c]["if"].endswith(f"needs.prepare.outputs.check_{c} == 'true' }}}}") and "with" not in jobs[c]
               for c in every), "each check runs when prepare asks for it, on the group commit (no merge inputs)")
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
    run = next(st for st in ci["jobs"]["test"]["steps"] if str(st.get("name", "")).startswith("tests ("))["run"]
    shard = ci["jobs"]["test-shard"]
    expect('[ "$GITHUB_EVENT_NAME" = merge_group ]; then' in run and "github.event_name == 'merge_group'" in shard["if"],
           "ci.yml: a merge group run is a full run (database tests and shards), like the tag queue's merge run")


def case_pr_build(w: World) -> None:
    print("a pull request with a placeholder is tested as the queue's numbered merge (pr-build)")
    # A world of its own: case_numbering leaves main at the last number below the placement upgrade.
    sub = w.tmp / "pr-build"
    sub.mkdir()
    w = World(sub)
    setup_numbering(w)
    n = 1
    surface = show(w, "contracts/v1/surface.txt")
    # Both fork from the same main; the first lands, so the second's contracts/vnext is a stale snapshot.
    placeholder_branch(w, "feat/pr-delta", "pr_delta", "CREATE TABLE pr_delta ();\n", surface.replace("fn d", "fn d3"))
    placeholder_branch(w, "feat/pr-first", "pr_first", "CREATE TABLE pr_first ();\n", surface.replace("fn f", "fn f3"))
    expect(w.run(w.approve("feat/pr-first")) == ["landed"], "another placeholder branch lands first")
    r = pr_checkout(w, 1, "feat/pr-delta")
    _, p = w.queue(r, "pr-build", "--branch", "feat/pr-delta", env={"GITHUB_REF": "refs/pull/1/merge"}, check=False)
    expect(p.returncode == 0, f"pr-build numbers a shallow pull request checkout ({p.stdout}{p.stderr})")
    names = sh("git", "ls-tree", "-r", "--name-only", "HEAD", cwd=r).stdout.split()
    got = sh("git", "show", f"HEAD:contracts/v{n + 2}/surface.txt", cwd=r, check=False).stdout
    expect(not any("NEXT_" in x or "vnext" in x for x in names) and "fn d3" in got and "fn f3" in got,
           f"the pull request is tested numbered, its contract merged with the version main froze since ({got!r})")
    head = sh("git", "rev-parse", "HEAD", cwd=r).stdout.strip()
    expect(w.run(w.approve("feat/pr-delta")) == ["landed"] and w.remote(CFG["target"]) == head,
           "the commit pr-build tested is the very commit the queue lands")
    # No placeholder: GitHub's merge ref is tested as it is.
    w.branch("feat/pr-plain", {"plain.txt": "plain\n"})
    r = pr_checkout(w, 2, "feat/pr-plain")
    before = sh("git", "rev-parse", "HEAD", cwd=r).stdout.strip()
    _, p = w.queue(r, "pr-build", "--branch", "feat/pr-plain", env={"GITHUB_REF": "refs/pull/2/merge"}, check=False)
    expect(p.returncode == 0 and sh("git", "rev-parse", "HEAD", cwd=r).stdout.strip() == before,
           "a pull request without a placeholder keeps GitHub's merge ref")
    # A branch the queue would refuse fails on its own pull request already.
    placeholder_branch(w, "feat/pr-stale", "pr_delta", "CREATE TABLE pr_delta_again ();\n")
    r = pr_checkout(w, 3, "feat/pr-stale")
    _, p = w.queue(r, "pr-build", "--branch", "feat/pr-stale", env={"GITHUB_REF": "refs/pull/3/merge"}, check=False)
    expect(p.returncode != 0 and "already landed" in p.stderr,
           f"a stale placeholder fails the pull request's own run ({p.stderr.strip()[-120:]})")


def check_mark_http() -> None:
    """mark_tested against a fake GitHub API: the status it posts, and a refused call reported, never raised."""
    print("tested mark (status API)")
    import http.server
    import threading
    got = []

    class H(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            got.append((self.path, self.headers.get("Authorization"), body))
            self.send_response(403 if "refuse" in self.path else 201)
            self.end_headers()
            self.wfile.write(b"{}")

        def log_message(self, *a):
            pass
    srv = http.server.HTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    api = f"http://127.0.0.1:{srv.server_port}"
    code = "import sys, queue; print(repr(queue.mark_tested(sys.argv[1])))"
    env = {k: v for k, v in os.environ.items() if k not in ("MQ_MARK_DIR", "MQ_MARK_TOKEN", "GITHUB_REPOSITORY")}

    def mark(sha: str, **extra) -> str:
        p = subprocess.run([sys.executable, "-c", code, sha], cwd=HERE, capture_output=True, text=True,
                           env={**env, "GITHUB_API_URL": api, "MQ_RUN_URL": "https://run.example.test/1", **extra})
        return p.stdout.strip() if p.returncode == 0 else f"exit {p.returncode}: {p.stderr.strip()[-200:]}"
    r = mark("a" * 40, MQ_MARK_TOKEN="t0k", GITHUB_REPOSITORY="o/r")
    expect(r == "''" and got and got[-1][0] == f"/repos/o/r/statuses/{'a' * 40}" and got[-1][1] == "Bearer t0k"
           and got[-1][2]["state"] == "success" and got[-1][2]["context"] == "merge-queue/tested",
           f"a landed merge gets a success status merge-queue/tested with the job token ({r}, {got[-1:]})")
    r = mark("refuse", MQ_MARK_TOKEN="t0k", GITHUB_REPOSITORY="o/r")
    expect("tested mark not set" in r and "403" in r, f"a refused status call is reported, not raised ({r})")
    r = mark("b" * 40)
    expect("tested mark not set" in r, f"no token: reported, not raised ({r})")
    srv.shutdown()
    import yaml
    for name in ("merge-queue.yml", "merge-queue-approval.yml"):
        doc = yaml.safe_load((ROOT / ".github/workflows" / name).read_text())
        lands = {k: j for k, j in doc["jobs"].items() if k.startswith("land-")}
        writers = sorted(k for k, j in doc["jobs"].items() if (j.get("permissions") or {}).get("statuses") == "write")
        want = sorted(lands) if lands else ["approval"]
        expect(writers == want, f"{name}: only the land jobs (and their caller) may set statuses ({writers})")
        # GitHub refuses a called workflow (the whole queue run) whose job asks for more than its caller allows.
        rank = {"none": 0, "read": 1, "write": 2}
        for k, j in doc["jobs"].items():
            if not str(j.get("uses", "")).startswith("./.github/workflows/"):
                continue
            ceiling = j.get("permissions") or {}
            called = yaml.safe_load((ROOT / j["uses"][2:]).read_text())
            over = [f"{n}.{perm}={lvl}" for n, cj in called["jobs"].items()
                    for perm, lvl in (cj.get("permissions") or {}).items()
                    if rank[lvl] > rank[ceiling.get(perm, "none")]]
            expect(not over, f"{name} {k}: no job of {j['uses']} asks for more than the caller allows ({over})")
        for k, j in lands.items():
            env_ = next(st for st in j["steps"] if st.get("id") == "l")["env"]
            expect(env_.get("MQ_MARK_TOKEN") == "${{ github.token }}",
                   f"{name} {k}: marks with the job token, so the status creator is github-actions[bot]")
def fail_fast_run(w: World, *select_args: str) -> list[tuple[str, str]]:
    """One merge-queue.yml run: select, then each entry in order until one whose checks failed. With `fail-fast: true`
    on the approval matrix, an entry with a failed check fails its leg and GitHub cancels the waiting legs."""
    out, _ = w.queue(w.runner(), "select", *select_args)
    done = []
    for spec in json.loads(out["tags"]):
        outcome = w.run(spec)[-1]
        done.append((spec, outcome))
        if outcome in ("red", "batch-red"):
            break
    return done


def case_fail_fast(w: World) -> None:
    print("fail-fast and triage")
    sys.path.insert(0, str(HERE))
    import triage
    drop_tags(w, *[t for t in sh("git", "tag", "-l", f"{CFG['tag_prefix']}*", cwd=w.origin).stdout.split()])
    before = w.remote(CFG["target"])
    w.branch("feat/fa", {"fa.txt": "a\n"})
    w.branch("feat/fb", {"fb.txt": "RED\n"})
    w.branch("feat/fc", {"fc.txt": "c\n"})
    ta, tb, tc = w.approve("feat/fa"), w.approve("feat/fb"), w.approve("feat/fc")
    done = fail_fast_run(w)
    expect(len(done) == 1 and " " in done[0][0] and done[0][1] == "red" and "| batch-red |" in w.log_text(),
           f"a red batch ends the run: no approval is then retried alone in it ({done})")
    expect(w.remote(CFG["target"]) == before and all(w.tag_exists(t) for t in (ta, tb, tc)),
           "nothing lands and every tag stays for the next run")
    log = w.log_text()
    head = {b: w.remote(b) for b in ("feat/fa", "feat/fb", "feat/fc")}
    p = triage.plan(log, {"feat/fb": {"state": "failure", "sha": "0" * 40}}, repo="o/r")
    expect(p["red"] == [] and not p["delete"],
           f"a failure on another commit than the approved head sends nothing back ({p['red']})")
    p = triage.plan(log, {"feat/fb": "failure"}, repo="o/r")
    expect(p["red"] == [] and not p["delete"], f"a failure with no sha sends nothing back ({p['red']})")
    tri = [sys.executable, str(HERE / "triage.py"), "--repo", "o/r"]
    r = sh(*tri, "--remote", "nowhere", cwd=w.runner(), check=False)
    expect(r.returncode == 2 and "cannot read" in r.stderr and "nowhere" in r.stderr,
           f"triage with a remote that has no log: a clear error, no traceback ({r.returncode}, {r.stderr[-200:]})")
    r = sh(*tri, "--remote", str(w.origin), cwd=w.runner(), check=False)
    expect(r.returncode == 0 and json.loads(r.stdout)["outcome"] == "batch-red",
           f"triage reads the log from --remote ({r.returncode}, {r.stderr[-200:]})")
    p = triage.plan(log, {ta: {"state": "success", "sha": head["feat/fa"]},
                          "feat/fb": {"state": "failure", "sha": head["feat/fb"]},
                          tc: {"state": "pending", "sha": head["feat/fc"]}}, repo="o/r")
    expect(p["red"] == [tb] and p["delete"] == [tb] and p["dispatch"] == {"exclude": tb},
           f"triage names the member red on its own, sends it back and re-dispatches without it ({p})")
    expect(any(":refs/tags/" + tb in c for c in p["commands"])
           and any("merge-queue.yml/dispatches" in c and f"inputs[exclude]={tb}" in c for c in p["commands"]),
           f"its commands delete that tag and dispatch with exclude ({p['commands']})")
    out, _ = w.queue(w.runner(), "select", "--exclude", tb)
    expect(tb not in out["tags"] and json.loads(out["tags"])[0] == f"{ta} {tc}",
           f"select --exclude leaves the red tag out of the batch and the singles ({out['tags']})")
    drop_tags(w, tb)
    done = fail_fast_run(w, "--exclude", tb)
    expect(done[0][1] == "landed" and not w.tag_exists(ta) and not w.tag_exists(tc),
           f"the re-dispatch lands the rest as one batch ({done})")
    p = triage.plan(log, {})
    expect(p["red"] == [] and p["dispatch"] == {} and not p["delete"],
           f"no member red on its own: a plain re-dispatch, which halves the batch, no tag deleted ({p})")
    p = triage.plan(log, {}, ci_fault=True)
    expect(p["dispatch"] is None and not p["delete"], f"a CI fault: hold, nothing dispatched or deleted ({p})")
    w.branch("feat/fd", {"fd.txt": "d\n"})
    w.branch("feat/fe", {"fe.txt": "e\n"})
    td, te = w.approve("feat/fd"), w.approve("feat/fe")
    out, _ = w.queue(w.runner(), "select", "--singles")
    expect(json.loads(out["tags"]) == [td, te], f"select --singles makes no batch ({out['tags']})")
    w.branch("feat/ff", {"ff.txt": "RED\n"})
    tf = w.approve("feat/ff")
    done = fail_fast_run(w, "--singles")
    expect([o for _, o in done] == ["landed", "landed", "red"] and not w.tag_exists(tf),
           f"singles: the green ones land, the red one loses its tag as a single ({done})")
    p = triage.plan(w.log_text(), {})
    expect(p["outcome"] == "red" and p["dispatch"] == {} and not p["delete"],
           f"after a single red: re-dispatch, delete nothing (the queue did) ({p})")
    # No triage at all: the next plain runs (a tag push, the schedule) heal the queue on their own, by halves.
    names = [f"feat/h{k}" for k in "abcdefgh"]
    for b in names:
        w.branch(b, {b.replace("/", "-") + ".txt": "RED\n" if b == "feat/hf" else "ok\n"})
    t = [w.approve(b) for b in names]
    bad = t[5]
    done = fail_fast_run(w)
    expect(done == [(" ".join(t), "red")], f"eight approvals with one red branch: one red batch ends its run ({done})")
    w.branch("feat/hi", {"hi.txt": "i\n"})
    ti = w.approve("feat/hi")
    done = fail_fast_run(w)
    expect(done == [(" ".join(t[:4]), "landed"), (" ".join(t[4:]), "red")],
           f"after a red batch: its first half lands, then its second half is red and ends the run ({done})")
    expect(all(w.tag_exists(x) for x in t[4:]), "a red half keeps every tag")
    out, _ = w.queue(w.runner(), "select", "--exclude", ti)
    expect(json.loads(out["tags"])[:2] == [" ".join(t[4:6]), " ".join(t[6:])],
           f"select --exclude of an approval outside the red batch still halves it ({out['tags']})")
    done = fail_fast_run(w)
    expect(done == [(" ".join(t[4:6]), "red")], f"the red half is halved again ({done})")
    done = fail_fast_run(w)
    expect(done == [(t[4], "landed"), (bad, "red")], f"down to the one red branch, alone ({done})")
    left = [x for x in t if w.tag_exists(x)]
    expect(left == t[6:] and not w.tag_exists(bad), f"only the red branch loses its tag without landing ({left})")
    done = fail_fast_run(w)
    expect(done[0] == (" ".join([*t[6:], ti]), "landed"),
           f"its red member out, the others and a newer approval batch again ({done})")
    files = sh("git", "ls-tree", "--name-only", CFG["target"], cwd=w.origin).stdout.split()
    expect([b for b in names if b.replace("/", "-") + ".txt" not in files] == ["feat/hf"],
           "one red branch of eight: the seven others landed")
    # A run stopped between the halves: what landed is not the red one, so the other half is still under suspicion.
    for b, text in (("feat/ja", "ok"), ("feat/jb", "ok"), ("feat/jc", "RED"), ("feat/jd", "ok")):
        w.branch(b, {b.replace("/", "-") + ".txt": text + "\n"})
    t = [w.approve(b) for b in ("feat/ja", "feat/jb", "feat/jc", "feat/jd")]
    fail_fast_run(w)
    expect(w.run(" ".join(t[:2])) == ["landed"], "the first half lands and the run is stopped there")
    w.branch("feat/je", {"je.txt": "e\n"})
    te = w.approve("feat/je")
    out, _ = w.queue(w.runner(), "select")
    expect(json.loads(out["tags"]) == [t[2], t[3], te],
           f"the next run halves what is left of the red batch and mixes nothing into it ({out['tags']})")
    # Its red member sent back by triage (no row in the log), or approved again after a fix: nothing left to look for.
    drop_tags(w, t[2])
    out, _ = w.queue(w.runner(), "select")
    expect(json.loads(out["tags"])[0] == f"{t[3]} {te}", f"the red member sent back: the rest batch ({out['tags']})")
    drop_tags(w, t[3], te)
    w.branch("feat/ka", {"ka.txt": "RED\n"})
    w.branch("feat/kb", {"kb.txt": "b\n"})
    ta, tb = w.approve("feat/ka"), w.approve("feat/kb")
    fail_fast_run(w)
    expect(fail_fast_run(w) == [(ta, "red")] and w.approve("feat/ka") == ta, "a red pair: the red one is found alone")
    out, _ = w.queue(w.runner(), "select")
    expect(" " in json.loads(out["tags"])[0], f"a red one found and approved again: batches again ({out['tags']})")
    drop_tags(w, ta, tb)
    import yaml
    doc = yaml.safe_load((ROOT / ".github/workflows/merge-queue.yml").read_text())
    on = doc.get("on", doc.get(True))
    inputs = (on.get("workflow_dispatch") or {}).get("inputs", {})
    sel = next(st for st in doc["jobs"]["select"]["steps"] if st.get("id") == "s")
    expect(doc["jobs"]["approval"]["strategy"].get("fail-fast") is True
           and doc["jobs"]["approval"]["strategy"].get("max-parallel") == 1,
           "merge-queue.yml: the approval matrix fails fast, one approval at a time")
    expect(set(inputs) == {"exclude", "singles"} and '--exclude "$EXCLUDE"' in sel["run"]
           and "--singles" in sel["run"] and set(sel["env"]) >= {"EXCLUDE", "SINGLES"},
           f"merge-queue.yml: a dispatch passes exclude and singles to select through env ({sorted(inputs)})")


def main() -> int:
    if shutil.which("git") is None:
        print("git is required")
        return 2
    with tempfile.TemporaryDirectory() as d:
        w = World(Path(d))
        for case in (case_clean, case_red, case_stale, case_push_during_checks, case_moved, case_conflict,
                     case_native,
                     case_required, case_build_mismatch, case_select_and_names, case_numbering,
                     case_pr_build, case_batch, case_fail_fast):
            try:
                case(w)
            except Exception as e:  # one broken case must not hide the others' results
                expect(False, f"{case.__name__} crashed: {str(e).strip().splitlines()[-1] if str(e).strip() else e!r}")
    check_python_pick()
    check_toml_reader()
    check_workflows()
    check_mark_http()
    if FAILS:
        print(f"merge queue self-test: {len(FAILS)} failed:\n  " + "\n  ".join(FAILS))
        return 1
    print("merge queue self-test: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
