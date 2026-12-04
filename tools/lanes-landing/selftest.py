#!/usr/bin/env python3
"""Self-test of tools/lanes-landing/land.py: local bare repositories stand in for transport and the kernel.

Every gate gets a planted approval that must be refused with its own outcome, and nothing may reach the kernel
repository unless the switch is on. Seconds, no network. Run: python3 tools/lanes-landing/selftest.py
"""
from __future__ import annotations

import copy
import hashlib
import os
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import land  # noqa: E402

FAILS: list[str] = []
BOT = "agency-kernel-bot[bot]"


def expect(ok: bool, what: str) -> None:
    print(("ok   " if ok else "FAIL ") + what)
    if not ok:
        FAILS.append(what)


def sh(cwd: Path, *args: str, input: str | None = None, env: dict | None = None) -> str:
    e = dict(os.environ, GIT_AUTHOR_NAME="lane", GIT_AUTHOR_EMAIL="lane@example.test", GIT_COMMITTER_NAME="lane",
             GIT_COMMITTER_EMAIL="lane@example.test", GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1",
             **(env or {}))
    p = subprocess.run(["git", "-C", str(cwd), *args], capture_output=True, text=True, input=input, env=e)
    if p.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)}: {p.stderr}")
    return p.stdout.strip()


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

    def approve(self, branch: str, sha: str, body: str = "reviewer: rev1\ntier: 2\nverdict: APPROVE\n",
                lightweight: bool = False, name: str | None = None) -> str:
        tag = name or f"approved/{branch}/{sha[:12]}"
        if lightweight:
            sh(self.lane, "tag", "-f", tag, sha)
        else:
            sh(self.lane, "tag", "-f", "-a", "-F", "-", tag, sha, input=body)
        sh(self.lane, "push", "-q", "-f", str(self.transport), f"refs/tags/{tag}")
        return tag

    def drop(self, tag: str) -> None:
        sh(self.lane, "push", "-q", str(self.transport), f":refs/tags/{tag}")

    def kernel_refs(self) -> dict:
        out = sh(self.kernel, "for-each-ref", "--format=%(refname) %(objectname)")
        return dict(line.split(" ") for line in out.splitlines())

    def landing(self, cfg: dict, live: bool) -> land.Landing:
        git = land.Git(self.work, land.auth_env([]))
        return land.Landing(git, cfg, str(self.transport), str(self.kernel), live)

    def run(self, cfg: dict, live: bool = False) -> dict:
        return {r.tag: r for r in self.landing(cfg, live).run()}


def config(**over) -> dict:
    cfg = land.load_config()
    cfg = copy.deepcopy(cfg)
    cfg["lane"] = [{"key": "proc", "prefixes": ["proc/"], "owns": ["**"]},
                   {"key": "kd1", "prefixes": ["kd1/"], "owns": ["src/**", "docs/*.md"]}]
    cfg.update(over)
    return cfg


def case_config() -> None:
    cfg = land.load_config()
    expect(cfg["tag_prefix"] == "approved/" and cfg["short_sha_len"] == 12, "config: the kernel queue's tag form")
    expect(".github/**" in cfg["protected"] and "tools/lanes-landing/**" in cfg["protected"],
           "config: workflows and the landing itself are protected")
    keys = [lane["key"] for lane in cfg["lane"]]
    expect(not set(keys) & set(cfg["reviewers"]), "config: no reviewer is also a lane that lands branches")
    for path in ("tools/ci/changes.py", "deny.toml", "tools/licences/gate.py", "tools/regen.sh", "scripts/mutate.sh",
                 "tools/contract/bump.py"):
        expect(land.matches(path, cfg["protected"]), f"config: {path} (a required check's verdict) is protected")
    expect(1 not in cfg["tiers"], "config: tier 1 does not land without the orchestrator (owner decision pending)")
    expect(len(keys) == len(set(keys)), "config: lane keys are unique")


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
    expect(ktag in refs, "ported: the kernel approval tag names the ported commit")
    expect(sh(w.kernel, "cat-file", "-t", refs.get(ktag, "0" * 40)) == "tag", "ported: the kernel tag is annotated")
    expect(sh(w.kernel, "rev-parse", f"{head}^@") == main, "ported: one commit, its parent is kernel main")
    expect(sh(w.kernel, "log", "-1", "--format=%an|%cn", head) == f"{BOT}|{BOT}", "ported: author and committer the bot")
    expect(sh(w.kernel, "rev-parse", f"{head}^{{tree}}") == sh(w.transport, "rev-parse", f"{sha}^{{tree}}"),
           "ported: the tree is main merged with the branch")
    body = sh(w.kernel, "log", "-1", "--format=%B", head)
    expect(body.splitlines()[0] == "Good change", "ported: the title is the lane's first subject")
    expect("Co-Authored-By: A <a@example.test>" in body and "Claude-Session" not in body,
           "ported: co-author kept, session link dropped")
    expect(f"Lanes-Approval: {sha[:12]}" in body, "ported: the approval is named in a trailer")
    expect(tag in sh(w.transport, "tag", "-l"), "ported: the transport tag stays (the next run says already)")

    res = w.run(cfg, live=True)
    expect(res[tag].outcome == "already", f"second run: already ({res[tag].outcome})")
    expect(w.kernel_refs() == refs, "second run: nothing pushed again")

    # A newer approval of the same branch replaces the port (the kernel queue drops the old one as stale).
    w.drop(tag)
    sha2 = w.branch("proc/good", {"src/b.txt": "newer\n"}, base="proc/good", msg="More")
    tag2 = w.approve("proc/good", sha2)
    res = w.run(cfg, live=True)
    expect(res[tag2].outcome == "ported", f"new approval of a ported branch: ported again ({res[tag2].outcome})")
    expect(w.kernel_refs()["refs/heads/proc/good"] == res[tag2].kernel_sha, "re-port: the branch moved to it")


def case_gates(root: Path) -> None:
    w = World(root / "gates")
    cfg = config()
    planted = {}
    s = w.branch("proc/stale", {"src/s.txt": "1\n"})
    planted["stale"] = w.approve("proc/stale", s)
    w.branch("proc/stale", {"src/s.txt": "2\n"}, base="proc/stale")
    # A lightweight tag reads as its commit's message: the lane could write the approval fields there itself.
    s = w.branch("proc/light", {"src/l.txt": "1\n"}, msg="Light\n\nreviewer: rev1\ntier: 2\nverdict: APPROVE\n")
    planted["invalid-light"] = w.approve("proc/light", s, lightweight=True)
    s = w.branch("proc/wrongsha", {"src/w.txt": "1\n"})
    planted["invalid-sha"] = w.approve("proc/wrongsha", s, name="approved/proc/wrongsha/0123456789ab")
    s = w.branch("proc/noverdict", {"src/n.txt": "1\n"})
    planted["invalid-verdict"] = w.approve("proc/noverdict", s, body="reviewer: rev1\ntier: 2\nverdict: CHANGES\n")
    s = w.branch("proc/self", {"src/x.txt": "1\n"})
    planted["self-review"] = w.approve("proc/self", s, body="reviewer: proc\ntier: 2\nverdict: APPROVE\n")
    s = w.branch("proc/who", {"src/y.txt": "1\n"})
    planted["unknown-reviewer"] = w.approve("proc/who", s, body="reviewer: kd1\ntier: 2\nverdict: APPROVE\n")
    s = w.branch("proc/tier", {"src/t.txt": "1\n"})
    planted["tier"] = w.approve("proc/tier", s, body="reviewer: rev1\ntier: 9\nverdict: APPROVE\n")
    s = w.branch("zz/nolane", {"src/z.txt": "1\n"})
    planted["no-lane"] = w.approve("zz/nolane", s)
    s = w.branch("proc/conflict", {"src/a.txt": "lane\n"})
    planted["conflict"] = w.approve("proc/conflict", s)
    s = w.branch("proc/wf", {".github/workflows/ci.yml": "x: 2\n"})
    planted["protected"] = w.approve("proc/wf", s)
    s = w.branch("proc/landing", {"tools/lanes-landing/config.toml": "max_in_flight = 99\n"})
    planted["protected-landing"] = w.approve("proc/landing", s)
    s = w.branch("kd1/outside", {"src/ok.txt": "1\n", "crates/k.rs": "x\n"})
    planted["unowned"] = w.approve("kd1/outside", s)
    s = w.branch("proc/merged", {"src/merged.txt": "1\n"}, msg="lands another way")
    planted["merged"] = w.approve("proc/merged", s)
    s = w.branch("proc/main", {"src/m.txt": "1\n"})
    planted["invalid-main"] = w.approve("main", s, name=f"approved/main/{s[:12]}")
    s = w.branch("proc/tier1", {"src/t1.txt": "1\n"})
    planted["tier-1"] = w.approve("proc/tier1", s, body="reviewer: rev1\ntier: 1\nverdict: APPROVE\n")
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
    sh(w.lane, "push", "-q", str(w.kernel), "main")
    before = w.kernel_refs()
    res = w.run(cfg, live=True)
    for want, tag in planted.items():
        got = res[tag].outcome
        outcome = want if want in ("self-review", "unknown-reviewer", "no-lane") else want.split("-")[0]
        expect(got == outcome,
               f"gate {want}: refused as {got} ({res[tag].reason})")
    expect(w.kernel_refs() == before, "gates: no refused approval reaches the kernel repository")


def case_full_and_leak(root: Path) -> None:
    w = World(root / "full")
    cfg = config(max_in_flight=1)
    s = w.branch("proc/one", {"src/1.txt": "1\n"})
    t1 = w.approve("proc/one", s)
    s = w.branch("proc/two", {"src/2.txt": "1\n"})
    t2 = w.approve("proc/two", s)
    res = w.run(cfg, live=True)
    expect(res[t1].outcome == "ported" and res[t2].outcome == "full",
           f"in flight: the first ports, the second waits ({res[t1].outcome}, {res[t2].outcome})")
    expect("refs/heads/proc/two" not in w.kernel_refs(), "in flight: the waiting one pushed nothing")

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
        t5 = w2.approve("proc/leaktitle", s, body=f"reviewer: rev1\ntier: 2\nverdict: APPROVE\ntitle: {planted}\n")
        before = w2.kernel_refs()
        res = w2.run(config(), live=True)
    finally:
        land.leak_check.load_hashes = real
    expect(res[t3].outcome == "leak", f"leak in a file: refused ({res[t3].outcome})")
    expect(res[t4].outcome == "leak", f"leak in the commit message: refused ({res[t4].outcome})")
    expect(res[t5].outcome == "leak", f"leak in the tag's title: refused ({res[t5].outcome})")
    expect(w2.kernel_refs() == before, "leak: nothing reaches the kernel repository")


def case_switch(root: Path) -> None:
    w = World(root / "switch")
    s = w.branch("proc/sw", {"src/sw.txt": "1\n"})
    w.approve("proc/sw", s)
    before = w.kernel_refs()
    argv = ["run", "--transport", str(w.transport), "--kernel", str(w.kernel), "--repo", str(w.work), "--live"]
    for value in ("", "off", "ON", "true"):
        env = dict(os.environ, LANES_LANDING=value) if value else {k: v for k, v in os.environ.items()
                                                                     if k != "LANES_LANDING"}
        p = subprocess.run([sys.executable, str(HERE / "land.py"), *argv], capture_output=True, text=True, env=env)
        expect(p.returncode == 0 and '"would-port"' in p.stdout and w.kernel_refs() == before,
               f"switch {value or 'unset'!s}: --live is a dry run")
    env = dict(os.environ, LANES_LANDING="on")
    p = subprocess.run([sys.executable, str(HERE / "land.py"), *argv], capture_output=True, text=True, env=env)
    expect(p.returncode == 0 and '"ported"' in p.stdout and "refs/heads/proc/sw" in w.kernel_refs(),
           f"switch on and --live: ported {p.stderr[-300:]}")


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
    expect("vars.LANES_LANDING == 'on'" in cond and "github.ref == 'refs/heads/main'" in cond,
           "workflow: the job runs only with the switch on, and only from main")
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
    expect(kernel.get("permission-contents") == "write" and kernel.get("permission-pull-requests") == "write"
           and not [k for k in kernel if k.startswith("permission-") and k not in
                    ("permission-contents", "permission-pull-requests")],
           "workflow: the kernel token asks for contents and pull requests write, nothing more")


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
        case_workflow()
    print(f"lanes-landing selftest: {len(FAILS)} failure(s)")
    return 1 if FAILS else 0


if __name__ == "__main__":
    sys.exit(main())
