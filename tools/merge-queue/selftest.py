#!/usr/bin/env python3
"""Self-test of the merge queue (tools/merge-queue/README.md), seconds, no network: a bare repository stands in for
GitHub and queue.py runs through the same steps the workflow runs (prepare; build + checks in another clone; land,
up to `attempts` times). Covers: a clean branch lands; a red check, a stale approval, a push during the checks, a
conflict and a skipped required check do not; the target moving is retried and then given up; tag names are
validated; and the workflow files are wired as the queue needs (generated files fresh, queue-only concurrency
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
        self.env = {"MQ_CONFIG": str(tmp / "config.toml")}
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


def case_red(w: World) -> None:
    print("planted failing check")
    before = w.remote(CFG["target"])
    w.branch("feat/red", {"planted.txt": "RED\n"})
    tag = w.approve("feat/red")
    got = w.run(tag)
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
    expect(sel[0] == t2 and t1 in sel and len(sel) == len(set(sel)),
           f"a pushed tag goes first and every other waiting approval follows, once ({out['tags']})")
    for t in (t1, t2):
        w.git("push", "--quiet", "origin", f":refs/tags/{t}")
    n, p = CFG["short_sha_len"], CFG["tag_prefix"]
    for bad in (f"{p}{CFG['target']}/{'a' * n}", f"{p}x;id/{'a' * n}", f"{p}a..b/{'a' * n}", f"{p}x$(id)/{'a' * n}",
                f"{p}feat/x/{'a' * (n - 1)}", f"{p}feat/x/{'A' * n}", f"other/feat/x/{'a' * n}"):
        out, _ = w.queue(w.runner(), "prepare", "--tag", bad, "--root", str(w.dev))
        expect(out["status"] == "invalid", f"tag {bad!r} is refused")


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
    expect(j.get("runs-on") == "${{ vars.AP_RUNS_ON && fromJSON(vars.AP_RUNS_ON) || 'ubuntu-latest' }}",
           "pr-closed.yml: runs-on follows the AP_RUNS_ON pattern")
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
    # Every queue job follows AP_RUNS_ON: a hosted-only job stops the whole queue when the hosted minutes run out
    # (lesson mq-runner-1).
    for name in ("merge-queue.yml", "merge-queue-approval.yml"):
        doc = yaml.safe_load((ROOT / ".github/workflows" / name).read_text())
        sys.path.insert(0, str(ROOT / "tools/merge-queue"))
        from gen_workflow import RUNS_ON
        hosted = [k for k, j in doc["jobs"].items() if "runs-on" in j and j["runs-on"] != RUNS_ON]
        expect(not hosted, f"{name}: every job's runs-on follows AP_RUNS_ON ({hosted})")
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


def main() -> int:
    if shutil.which("git") is None:
        print("git is required")
        return 2
    with tempfile.TemporaryDirectory() as d:
        w = World(Path(d))
        for case in (case_clean, case_red, case_stale, case_push_during_checks, case_moved, case_conflict,
                     case_required, case_build_mismatch, case_select_and_names):
            try:
                case(w)
            except Exception as e:  # one broken case must not hide the others' results
                expect(False, f"{case.__name__} crashed: {str(e).strip().splitlines()[-1] if str(e).strip() else e!r}")
    check_python_pick()
    check_toml_reader()
    check_workflows()
    if FAILS:
        print(f"merge queue self-test: {len(FAILS)} failed:\n  " + "\n  ".join(FAILS))
        return 1
    print("merge queue self-test: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
