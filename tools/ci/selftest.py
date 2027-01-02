#!/usr/bin/env python3
"""Self-test of the CI change gate (tools/ci/README.md): seconds, no network.

1. Planted diffs in a scratch repository, through the real git path of changes.py: a docs-only merge skips the build,
   anything else (code, a document a test reads, an empty merge, a non-merge HEAD, a base that is not HEAD's first
   parent, a push) builds everything; mutation entries are picked by their wall file, never a `ci: false` one.
2. Wiring: the gate's output is read with the exact expression in ci.yml (a typo would skip every step on every run),
   the gate step is the one that runs changes.py; pull-request tests skip the database; nightly.yml runs the rest.
3. The cache prune keeps dependency builds and drops the workspace's own.
4. Runner speed (runner-speed.sh, docs/runner.md "Speed"): mold is switched on only on a self-hosted runner, only
   when present and working, keeps `-D warnings`; the image's sccache settings are never set or overridden; and the step runs before any cargo step of every job
   that has it, under `runner.environment == 'self-hosted'`.
5. Routing: every workflow job runs GitHub-hosted (a plain hosted label: never self-hosted, no runner group, no
   expression) and no workflow reads AP_RUNS_ON or AP_RUNNER_UNTIL, because the repository is public; every
   self-hosted form planted on one job of each class (secrets, write token, CI, nightly, scheduled, queue) fails.
   Hosted-only workflows (the 15-minute watchdog) also have no job `if`.
6. Script paths: a `run:` that calls a repository script by a root-relative path (tools/, scripts/, tests/, .github/)
   runs from the repository root, or calls it through $GITHUB_WORKSPACE; a planted spike-directory step fails it.
7. Concurrency (concurrency.py): every workflow's group and cancel-in-progress, evaluated for a run: pushes to main
   share one group without sha or run id and are never cancelled, pull requests cancel their older run, merge-queue
   runs keep one group per merge commit; a planted violation of each fails.
8. Mutation registry: the pre-commit hook and ci.yml's `check` job (unconditionally) run `scripts/mutate.sh --check`,
   which refuses an entry whose search text is not exactly once in its file (a planted stale entry fails it), and a
   `fails_with` that is generic (`left == right`, any line every failing test prints, an alternation with one, or an
   alternative that is only an HTTP status) or
   shared with another entry (older ones: tools/mutations/fails_with_allow.yaml, only shrinks); no `fails_with` pins
   a contract version. A run whose test runners report that no test ran (cargo `test result: ... 0 passed; 0
   failed`; node, which counts a file in which no test ran as one test named after it, only such files), baseline
   or mutated, is refused as `no-tests`, never a pass or a survivor (real node runs on planted files, TAP and spec;
   a passing run that tested stays a survivor).
"""
from __future__ import annotations

import copy
import importlib.util
import json
import os
import re
import shutil
import shlex
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import yaml

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(ROOT / ".github/actions/rust-cache"))
sys.path.insert(0, str(ROOT / "tools/mutations"))
import changes  # noqa: E402
import concurrency  # noqa: E402
import prune  # noqa: E402
import registry  # noqa: E402  (tools/mutations: the union of tests/mutations.d/*.yaml)
import s4_security  # noqa: E402
import shards  # noqa: E402  (tools/mutations: the nightly's parts)

FAILS: list[str] = []
GATE = "steps.changes.outputs.rust == 'true'"
TOOLCHAIN_GATE = GATE


def expect(ok: bool, what: str) -> None:
    print(("ok    " if ok else "FAIL  ") + what)
    if not ok:
        FAILS.append(what)


ENTRIES = [
    {"id": "wall-a", "file": "crates/kernel/src/records.rs"},
    {"id": "wall-b", "file": "spikes/s9-login/src/x.ts", "dir": "spikes/s9-login"},
    {"id": "wall-off", "file": "crates/kernel/src/records.rs", "ci": False},
]


def sh(cwd: Path, *args: str) -> str:
    env = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.invalid", "GIT_COMMITTER_NAME": "t",
           "GIT_COMMITTER_EMAIL": "t@example.invalid", "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null"}
    return subprocess.run(args, cwd=cwd, check=True, capture_output=True, text=True, env=env).stdout.strip()


def run(repo: Path, event: str, base: str = "") -> dict[str, str]:
    args = [sys.executable, str(HERE / "changes.py"), "--event", event, "--list", str(repo / "mutations.yaml")]
    if base:
        args += ["--base", base]
    env = {k: v for k, v in os.environ.items() if k != "GITHUB_OUTPUT"}
    env["CHANGES_ROOT"] = str(repo)
    p = subprocess.run(args, check=True, capture_output=True, text=True, env=env)
    return dict(line.split("=", 1) for line in p.stdout.splitlines())


def merge_with(d: Path, name: str, files: dict[str, str]) -> tuple[Path, str]:
    """A repository whose HEAD merges a branch that writes `files` into main; returns (repo, main sha)."""
    repo = d / name
    repo.mkdir()
    sh(repo, "git", "init", "-q", "-b", "main")
    (repo / "mutations.yaml").write_text(yaml.safe_dump({"format": "mutations/1", "mutations": ENTRIES}))
    (repo / "README.md").write_text("x\n")
    (repo / "spikes/s9-login").mkdir(parents=True)
    (repo / "spikes/s9-login/package-lock.json").write_text("{}\n")
    sh(repo, "git", "add", "-A")
    sh(repo, "git", "commit", "-qm", "base")
    sh(repo, "git", "checkout", "-qb", "topic")
    for rel, text in files.items():
        (repo / rel).parent.mkdir(parents=True, exist_ok=True)
        (repo / rel).write_text(text)
    sh(repo, "git", "add", "-A")
    sh(repo, "git", "commit", "-qm", "topic", "--allow-empty")
    sh(repo, "git", "checkout", "-q", "main")
    (repo / "main-only.rs").write_text("main moved\n")  # main gained code after the branch: must not count
    sh(repo, "git", "add", "-A")
    sh(repo, "git", "commit", "-qm", "main moved")
    main = sh(repo, "git", "rev-parse", "HEAD")
    sh(repo, "git", "merge", "-q", "--no-ff", "-m", "merge", "topic")
    return repo, main


def planted(d: Path) -> None:
    print("planted diffs")
    repo, main = merge_with(d, "docs", {"docs/a.md": "a\n", "docs/x/y.md": "y\n", "BRIEF.md": "b\n",
                                        ".claude/skills/s/SKILL.md": "s\n"})
    r = run(repo, "pull_request")
    expect(r["rust"] == "false" and r["mutations"] == "" and r["files"] == "4",
           f"a docs-only merge skips the build and runs no mutation ({r})")
    r = run(repo, "push", main)
    expect(r["rust"] == "false", f"the queue's merge (--base = first parent) is diffed the same way ({r})")
    r = run(repo, "push")
    expect(r["rust"] == "true" and r["files"] == "all" and r["mutations"] == "wall-a,wall-b",
           f"a push builds everything and selects every CI entry ({r})")
    r = run(repo, "workflow_dispatch")
    expect(r["rust"] == "true", "a dispatch builds everything")
    r = run(repo, "push", sh(repo, "git", "rev-parse", "HEAD^2"))
    expect(r["rust"] == "true" and r["files"] == "all", f"a --base that is not HEAD's first parent builds everything ({r})")
    r = run(repo, "push", "no-such-ref")
    expect(r["rust"] == "true" and r["files"] == "all", f"an unknown --base builds everything ({r})")
    sh(repo, "git", "checkout", "-q", "HEAD^2")
    r = run(repo, "pull_request")
    expect(r["rust"] == "true" and r["files"] == "all", f"a HEAD that is not a merge builds everything ({r})")

    for name, files in (("lessons", {"docs/lessons.md": "l\n"}), ("guards", {"docs/guards.md": "g\n"}),
                        ("lessonsd", {"docs/lessons.d/b.md": "l\n"}), ("nested-readme", {"crates/k/README.md": "r\n"}),
                        ("code", {"docs/a.md": "a\n", "crates/k/src/lib.rs": "fn f() {}\n"}),
                        ("workflow", {".github/workflows/ci.yml": "x: 1\n"}), ("empty", {})):
        repo, _ = merge_with(d, name, files)
        r = run(repo, "pull_request")
        expect(r["rust"] == "true", f"{name}: builds ({r})")

    repo, _ = merge_with(d, "walls", {"crates/kernel/src/records.rs": "w\n", "spikes/s9-login/src/x.ts": "w\n"})
    r = run(repo, "pull_request")
    expect(r["mutations"] == "wall-a,wall-b", f"changed walls pick their CI entries only, not ci: false ({r})")
    expect(r["mutation_dirs"] == "spikes/s9-login", f"npm directories of the picked entries ({r})")
    repo, _ = merge_with(d, "test-only", {"crates/kernel/src/tests/x.rs": "t\n"})
    r = run(repo, "pull_request")
    expect(r["mutations"] == "", f"a change outside every wall file picks no entry ({r})")


def wiring() -> None:
    print("workflow wiring")
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
    steps = ci["jobs"]["check"]["steps"]
    gate = [s for s in steps if s.get("id") == "changes"]
    expect(len(gate) == 1 and "tools/ci/changes.py" in gate[0].get("run", ""), "ci.yml: step `changes` runs changes.py")
    conds = [str(s["if"]) for s in steps if "if" in s]
    bad = [c for c in conds if "steps.changes" in c and c not in (GATE, TOOLCHAIN_GATE)]
    tc = [s for s in steps if s.get("id") == "toolchain"]
    expect(len(tc) == 1 and tc[0].get("uses") == "./.github/actions/toolchain",
           "ci.yml: the toolchain comes from the pinned action")
    # One pin (ADR 028): every workflow gets Rust through .github/actions/toolchain, which reads rust-toolchain.toml
    # and skips the install only when the runner image's rustc is that exact version.
    direct = [f.name for f in (ROOT / ".github/workflows").glob("*.yml") if "dtolnay/rust-toolchain" in f.read_text()]
    expect(not direct, f"no workflow installs Rust around the pin ({direct})")
    act = (ROOT / ".github/actions/toolchain/action.yml").read_text()
    pin = (ROOT / "rust-toolchain.toml").read_text()
    expect('channel = "' in pin and "rust-toolchain.toml" in act and '"rustc $version "*' in act
           and "steps.pin.outputs.baked != 'true'" in act, "the toolchain action compares the image's rustc to the pin")
    expect(conds and not bad, f"ci.yml: every gated step reads exactly `{GATE}` ({bad})")
    expect(not [s for s in steps if "cargo test" in s.get("run", "")], "ci.yml: `check` leaves the tests to `test`")
    tsteps = ci["jobs"]["test"]["steps"]
    expect([s for s in tsteps if s.get("id") == "changes"] and
           all(str(s["if"]) in (GATE, TOOLCHAIN_GATE) for s in tsteps if "steps.changes" in str(s.get("if", ""))),
           "ci.yml: `test` runs changes.py and gates on it like `check`")
    tests = [s for s in tsteps if "cargo test" in s.get("run", "")]
    expect(len(tests) == 1 and tests[0].get("if") == GATE, "ci.yml: the tests run under the gate, not unconditionally off")

    # Free disk (orch #196): the merge run's archives are extracted on a hosted runner's disk, so both jobs that
    # extract one free it first, before any step that runs nextest. It frees in the background (1 Jan): started before
    # the step it overlaps (the cache restore, the archive download), waited for before the first nextest step.
    for job, overlap in (("test", "rust-cache"), ("test-shard", "actions/download-artifact")):
        js = ci["jobs"][job]["steps"]
        start = [i for i, s in enumerate(js) if "tools/ci/free-disk.sh start" in s.get("run", "")]
        done = [i for i, s in enumerate(js) if "tools/ci/free-disk.sh wait" in s.get("run", "")]
        other = [i for i, s in enumerate(js) if "tools/ci/free-disk.sh" in s.get("run", "")]
        nx = [i for i, s in enumerate(js) if re.search(r"nextest\.sh (run|archive|smoke) ", s.get("run", ""))]
        over = [i for i, s in enumerate(js) if str(s.get("uses", "")).startswith(("./.github/actions/" + overlap, overlap))]
        expect(len(start) == 1 and len(done) == 1 and len(other) == 2 and nx and over
               and start[0] < min(over) and done[0] < min(nx),
               f"ci.yml: `{job}` starts freeing the disk before `{overlap}` and waits for it before nextest")
    fd = (ROOT / "tools/ci/free-disk.sh").read_text()
    expect("/usr/share/dotnet" in fd and "df -h" in fd, "free-disk.sh removes unused toolsets and logs the free space")
    # Only a GitHub-hosted runner loses the toolsets (rev8 #768): run with a stand-in for sudo that records its call.
    with tempfile.TemporaryDirectory() as t:
        log = Path(t) / "sudo.log"
        fake(Path(t), "sudo", f'echo "$@" >> "{log}"')
        for env_value, removes in (("github-hosted", True), ("self-hosted", False), (None, False)):
            log.write_text("")
            env = {k: v for k, v in os.environ.items() if k != "RUNNER_ENVIRONMENT"}
            env["PATH"] = f"{t}:{env['PATH']}"
            if env_value is not None:
                env["RUNNER_ENVIRONMENT"] = env_value
            p = subprocess.run(["bash", str(ROOT / "tools/ci/free-disk.sh")], capture_output=True, text=True, env=env)
            ran = "/usr/share/dotnet" in log.read_text()
            expect(p.returncode == 0 and ran == removes,
                   f"free-disk.sh with RUNNER_ENVIRONMENT={env_value or 'unset'} {'removes' if removes else 'removes nothing'}")
        # start / wait: wait gives the background run's log and status; without a start it fails, never passes.
        env = {**os.environ, "PATH": f"{t}:{os.environ['PATH']}", "RUNNER_ENVIRONMENT": "github-hosted",
               "RUNNER_TEMP": t}
        log.write_text("")
        s = subprocess.run(["bash", str(ROOT / "tools/ci/free-disk.sh"), "start"], capture_output=True, text=True,
                           env=env)
        w = subprocess.run(["bash", str(ROOT / "tools/ci/free-disk.sh"), "wait"], capture_output=True, text=True, env=env)
        expect(s.returncode == 0 and w.returncode == 0 and "free disk before" in w.stdout
               and "/usr/share/dotnet" in log.read_text(),
               f"free-disk.sh start, then wait: the background run removed the toolsets and wait prints its log ({w})")
        fake(Path(t), "sudo", "exit 3")
        subprocess.run(["bash", str(ROOT / "tools/ci/free-disk.sh"), "start"], capture_output=True, env=env)
        w = subprocess.run(["bash", str(ROOT / "tools/ci/free-disk.sh"), "wait"], capture_output=True, text=True, env=env)
        expect(w.returncode == 3, f"free-disk.sh wait fails as the background run failed ({w.returncode})")
        with tempfile.TemporaryDirectory() as t2:
            w = subprocess.run(["bash", str(ROOT / "tools/ci/free-disk.sh"), "wait"], capture_output=True, text=True,
                               env={**env, "RUNNER_TEMP": t2})
            expect(w.returncode != 0, "free-disk.sh wait with no start in the job fails")

    # Smoke gate (ADR 028): a pull request's tests run without the database; the queue's merge run keeps it.
    run = tests[0].get("run", "") if tests else ""
    expect("unset KERNEL_TEST_DB KERNEL_REQUIRE_DB" in run and "inputs.merge_sha" in str(tests[0].get("env", {}))
           if tests else False, "ci.yml: pull-request tests skip the database, the queue's merge run keeps it")
    # Nightly (ADR 028): never on a pull request; full suite with the database, every mutation, one red issue.
    nightly = yaml.safe_load((ROOT / ".github/workflows/nightly.yml").read_text())
    on = nightly.get("on", nightly.get(True))
    expect(set(on) == {"schedule", "workflow_dispatch"}, f"nightly.yml: schedule and dispatch only ({sorted(on)})")
    jobs = nightly["jobs"]
    expect("cargo test --workspace --all-features" in str(jobs["tests"]["steps"])
           and jobs["tests"].get("env", {}).get("KERNEL_REQUIRE_DB") == "1", "nightly.yml: full suite with the database")
    expect("scripts/mutate.sh --ci" in str(jobs["mutate"]["steps"]), "nightly.yml: every CI mutation entry")
    rep = jobs["report"]
    expect(str(rep.get("if")) == "${{ always() }}" and set(rep["needs"]) == {"mutate", "tests", "s8"}
           and "labels=nightly-red" in str(rep["steps"]), "nightly.yml: any red opens or updates the nightly-red issue")
    runs = " ".join(str(st.get("run", "")) for st in rep["steps"])
    expect(not re.search(r"(^|[\s;|(])gh\s", runs) and "curl" in runs and rep["permissions"].get("issues") == "write",
           "nightly.yml report: the issue goes through the REST API with the job token, not the gh CLI")
    # The shards run every CI entry once: numbered 0 to N-1, each asks for its part of N, and the parts are the registry.
    strategy, steps = jobs["mutate"]["strategy"], jobs["mutate"]["steps"]
    n = len(strategy["matrix"]["shard"])
    pick = next(st for st in steps if st.get("id") == "pick")
    expect(strategy["matrix"] == {"shard": list(range(n))} and strategy["fail-fast"] is False
           and pick["env"]["SHARD"] == "${{ matrix.shard }}/${{ strategy.job-total }}"
           and 'args=(--shard "$SHARD")' in pick["run"] and "args=${args[*]}" in pick["run"],
           "nightly.yml mutate: shard K of N runs part K of N of the CI entries")
    expect(strategy.get("max-parallel", n) <= 4, "nightly.yml mutate: at most 4 shards at a time (slots shared with the merge queue)")
    entries = [m for m in registry.load(ROOT / "tests/mutations.d") if m.get("ci", True) is not False]
    parts = shards.split(entries, n)
    expect(len(parts) == n and all(parts) and sorted(m["id"] for p in parts for m in p) == sorted(m["id"] for m in entries),
           f"tools/mutations/shards.py: the {n} parts hold every CI entry once, none is empty")
    few = shards.split(entries[:2], 5)
    expect(sorted(m["id"] for p in few for m in p) == sorted(m["id"] for m in entries[:2]), "shards.py: more parts than entries loses none")
    ui = " ".join(str(st.get("run", "")) for st in steps if "browser" in str(st.get("if", "")))
    expect(all(x in ui for x in ("playwright install", "run -s compile", "build:web", "build:native-web")),
           "nightly.yml mutate: the Playwright entries find their browser, documents and builds")
    others = [f.name for f in (ROOT / ".github/workflows").glob("*.yml")
              if "scripts/mutate.sh --ci" in f.read_text() and f.name != "nightly.yml"]
    expect(not others, f"no pull-request workflow runs the mutation catalogue ({others})")

SPEED = "tools/ci/runner-speed.sh"
SPEED_IF = "runner.environment == 'self-hosted'"
# Workflow file -> jobs whose steps must run the speed step (inert on GitHub-hosted runners, which every job uses now).
SPEED_JOBS = {"ci.yml": ("check", "test"), "nightly.yml": ("mutate",), "s8-metrics.yml": ("test",)}


def fake(bin_dir: Path, name: str, body: str) -> None:
    f = bin_dir / name
    f.write_text("#!/bin/sh\n" + body + "\n")
    f.chmod(0o755)


def speed_run(d: Path, name: str, tools: dict[str, str], env: dict[str, str]) -> tuple[dict[str, str], str]:
    """Runs runner-speed.sh with only `tools` (fakes) and basic utilities on PATH; returns (GITHUB_ENV, stdout)."""
    case = d / "speed" / name
    bin_dir = case / "bin"
    bin_dir.mkdir(parents=True)
    for util in ("bash", "mkdir", "mktemp", "rm", "uname", "printf"):
        real = shutil.which(util)
        if real and not (bin_dir / util).exists():
            (bin_dir / util).symlink_to(real)
    for tool, body in tools.items():
        if (bin_dir / tool).is_symlink():
            (bin_dir / tool).unlink()
        fake(bin_dir, tool, body)
    out = case / "github_env"
    out.write_text("")
    base = {"PATH": str(bin_dir), "GITHUB_ENV": str(out), "RUNNER_ENVIRONMENT": "self-hosted",
            "RUSTFLAGS": "-D warnings"}
    base.update(env)
    base = {k: v for k, v in base.items() if v is not None}
    p = subprocess.run([shutil.which("bash"), str(ROOT / SPEED)], capture_output=True, text=True, env=base)
    if p.returncode != 0:
        FAILS.append(f"runner-speed.sh exits {p.returncode} in case {name}: {p.stderr}")
    got = dict(line.split("=", 1) for line in out.read_text().splitlines() if line)
    return got, p.stdout


def speed_case(d: Path) -> None:
    print("runner speed")
    ok, bad = "exit 0", "exit 1"
    x86 = 'case "$1" in -s) echo Linux;; -m) echo x86_64;; esac'
    arm = 'case "$1" in -s) echo Linux;; -m) echo aarch64;; esac'
    cc_mold = 'for a in "$@"; do [ "$a" = -fuse-ld=mold ] && exit 0; done; exit 1'
    all_tools = {"sccache": ok, "mold": ok, "uname": x86, "cc": cc_mold}
    image = {"RUSTC_WRAPPER": "sccache", "SCCACHE_DIR": "/sccache"}  # what the runner image sets in its ENV
    mold = "-D warnings -C link-arg=-fuse-ld=mold"
    cache_keys = {"RUSTC_WRAPPER", "SCCACHE_DIR", "SCCACHE_CACHE_SIZE"}

    got, out = speed_run(d, "full", all_tools, image)
    expect(got == {"RUSTFLAGS": mold}, f"self-hosted x86_64 with mold: -D warnings kept, mold appended, nothing else ({got})")
    expect("sccache in use" in out, f"the image's sccache is reported in use ({out.strip()})")
    for name, env in (("no-image-env", {}), ("wrapper-empty", {"RUSTC_WRAPPER": ""}),
                      ("wrapper-other", {"RUSTC_WRAPPER": "other", "SCCACHE_DIR": "/elsewhere"})):
        got, _ = speed_run(d, name, all_tools, env)
        expect(not cache_keys & got.keys(), f"{name}: sccache settings are never set or overridden ({got})")
    got, out = speed_run(d, "image-no-binary", {"mold": ok, "uname": x86, "cc": cc_mold}, image)
    expect(not cache_keys & got.keys() and "no sccache on PATH" in out,
           f"RUSTC_WRAPPER=sccache without the binary is reported, not changed ({got}, {out.strip()})")
    got, _ = speed_run(d, "hosted", all_tools, {**image, "RUNNER_ENVIRONMENT": "github-hosted"})
    expect(got == {}, f"GitHub-hosted: nothing changes even with mold present ({got})")
    got, _ = speed_run(d, "unset-env", all_tools, {"RUNNER_ENVIRONMENT": None})
    expect(got == {}, f"no RUNNER_ENVIRONMENT: nothing changes ({got})")
    got, _ = speed_run(d, "none", {"uname": x86, "cc": cc_mold}, {})
    expect(got == {}, f"self-hosted without mold: the default linker ({got})")
    got, _ = speed_run(d, "cc-no-mold", {**all_tools, "cc": bad}, image)
    expect(got == {}, f"mold is not used when cc cannot link with it ({got})")
    got, _ = speed_run(d, "arm", {**all_tools, "uname": arm}, image)
    expect(got == {}, f"mold only on x86_64 Linux ({got})")
    got, _ = speed_run(d, "no-rustflags", all_tools, {"RUSTFLAGS": None})
    expect(got == {"RUSTFLAGS": "-C link-arg=-fuse-ld=mold"}, f"no RUSTFLAGS before: mold flag alone ({got})")


def speed_wiring() -> None:
    print("runner speed wiring")
    for wf, jobs in SPEED_JOBS.items():
        doc = yaml.safe_load((ROOT / ".github/workflows" / wf).read_text())
        for job in jobs:
            steps = doc["jobs"][job]["steps"]
            idx = [i for i, s in enumerate(steps) if SPEED in str(s.get("run", ""))]
            expect(len(idx) == 1 and str(steps[idx[0]].get("if")) == SPEED_IF,
                   f"{wf} {job}: one speed step, under `{SPEED_IF}`")
            if len(idx) != 1:
                continue
            first = next((i for i, s in enumerate(steps) if "cargo " in str(s.get("run", ""))
                          or "rust-toolchain" in str(s.get("uses", "")) or "rust-cache" in str(s.get("uses", ""))
                          or "pack-checks" in str(s.get("uses", ""))), len(steps))
            expect(idx[0] < first, f"{wf} {job}: the speed step runs before the toolchain, cache and cargo steps")
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
    expect(ci["env"].get("RUSTFLAGS") == "-D warnings", "ci.yml: the workflow still sets RUSTFLAGS=-D warnings")
    # Settings the runner image owns: a workflow, job or step `env:` would override the image's ENV on the runner.
    image_owned = {"RUSTC_WRAPPER", "SCCACHE_DIR", "MUTATE_SCRATCH", "MUTATE_TARGET_DIR"}
    for p in sorted((ROOT / ".github/workflows").glob("*.yml")):
        doc = yaml.safe_load(p.read_text())
        envs = [doc.get("env") or {}] + [j.get("env") or {} for j in doc["jobs"].values()]
        envs += [s.get("env") or {} for j in doc["jobs"].values() for s in j.get("steps") or []]
        hit = sorted(image_owned & {k for e in envs for k in e})
        expect(not hit, f"{p.name}: no env: sets a runner-image setting ({hit})")
    mut = yaml.safe_load((ROOT / ".github/workflows/nightly.yml").read_text())
    run = [s for s in mut["jobs"]["mutate"]["steps"] if "scripts/mutate.sh --ci --jobs" in str(s.get("run", ""))]
    expect(len(run) == 1 and 'MUTATE_TARGET_DIR="${MUTATE_TARGET_DIR:-$GITHUB_WORKSPACE/target}"' in run[0]["run"],
           "nightly.yml: GitHub-hosted keeps the restored target, the runner's MUTATE_TARGET_DIR wins when set")

# Routing: the repository is public, so every job runs GitHub-hosted, whatever any repository variable says. A
# self-hosted runner would run a fork's pull request code on that machine, and jobs holding environment secrets
# (deploy.yml dev/staging/prod) or a write token (merge-queue-approval.yml land-N) would hand those to it.
# runs-on is a plain GitHub-hosted label: no list, no runner group, no expression, no `self-hosted`.
HOSTED_RUNS_ON = re.compile(r"(ubuntu|macos|windows)-(latest|\d+(\.\d+)?)")
# Repository variables that once routed jobs to the self-hosted runner (docs/runner.md): no workflow reads them.
ROUTING_VARS = ("AP_RUNS_ON", "AP_RUNNER_UNTIL")
# Old routing forms, for the planted cases below.
ROUTED_RUNS_ON = "${{ vars.AP_RUNS_ON && fromJSON(vars.AP_RUNS_ON) || 'ubuntu-latest' }}"
TWIN_HOSTED_IF, TWIN_AP_IF, TWIN_AP_RUNS_ON = "${{ !vars.AP_RUNS_ON }}", "${{ vars.AP_RUNS_ON }}", "${{ fromJSON(vars.AP_RUNS_ON) }}"
# Workflows that must also never be skipped by a job `if` (an unset variable once skipped every watchdog run).
HOSTED_ONLY = {
    "watchdog.yml": "scheduled every 15 minutes: a job `if` could skip it silently, as the AP_RUNS_ON gate did",
}
# One job per class of workflow, each planted with every self-hosted form below: secrets, write token, CI, nightly,
# scheduled with issues: write, the queue's select, the pull-request closer, the macOS build.
PLANT_JOBS = (("deploy.yml", "prod"), ("deploy.yml", "dev"), ("merge-queue-approval.yml", "land-1"),
              ("merge-queue-approval.yml", "prepare-1"), ("merge-queue.yml", "select"), ("ci.yml", "check"),
              ("ci.yml", "test"), ("nightly.yml", "mutate"), ("nightly.yml", "report"), ("s8-metrics.yml", "test"),
              ("watchdog.yml", "watch"), ("pr-closed.yml", "cancel"), ("leaks.yml", "check"),
              ("demo-binary.yml", "bundle"))
SELF_HOSTED_FORMS = {
    "the [self-hosted, ap] labels": {"runs-on": ["self-hosted", "ap"]},
    "a plain self-hosted label": {"runs-on": "self-hosted"},
    "a hosted label with a suffix": {"runs-on": "ubuntu-latest-ap"},
    "a hosted label in a list with self-hosted": {"runs-on": ["ubuntu-latest", "self-hosted"]},
    "a runner group": {"runs-on": {"group": "ap", "labels": ["ap"]}},
    "the routed runs-on": {"runs-on": ROUTED_RUNS_ON},
    "the gated fromJSON runs-on": {"if": TWIN_AP_IF, "runs-on": TWIN_AP_RUNS_ON},
    "an expression runs-on": {"runs-on": "${{ inputs.runner || 'ubuntu-latest' }}"},
    "a hosted job gated off by AP_RUNS_ON": {"if": TWIN_HOSTED_IF},
    "AP_RUNNER_UNTIL in a step env": {"steps": [{"run": "true", "env": {"UNTIL": "${{ vars.AP_RUNNER_UNTIL }}"}}]},
}


def hosted_only(job: dict) -> bool:
    """A HOSTED_ONLY job: the plain hosted label and no job `if` (the general rule checks the rest)."""
    return job.get("runs-on") == "ubuntu-latest" and "if" not in job


def routing_problems(workflows: dict[str, dict]) -> list[str]:
    """Jobs that could run on a self-hosted runner, read a routing variable, or (HOSTED_ONLY) be skipped."""
    bad = []
    for wf, doc in sorted(workflows.items()):
        top = {k: v for k, v in doc.items() if k != "jobs"}
        read = [v for v in ROUTING_VARS if v in str(top)]
        if read:
            bad.append(f"{wf}: reads {read} outside its jobs (no workflow reads a runner routing variable)")
        for name, job in (doc.get("jobs") or {}).items():
            where = f"{wf} {name}"
            read = [v for v in ROUTING_VARS if v in str(job)]
            if read:
                bad.append(f"{where}: reads {read} (no job reads a runner routing variable)")
            if "uses" in job:
                # A reusable workflow call: only this repository's own workflows, whose jobs are checked here. A call to
                # another repository's workflow runs jobs this rule never sees.
                called = str(job["uses"]).removeprefix("./.github/workflows/")
                if called == job["uses"] or called not in workflows:
                    bad.append(f"{where}: uses {job['uses']!r} is not a workflow of this repository "
                               "(./.github/workflows/<file>)")
                continue
            runs_on = job.get("runs-on")
            if not (isinstance(runs_on, str) and HOSTED_RUNS_ON.fullmatch(runs_on)):
                bad.append(f"{where}: runs-on {runs_on!r} is not a plain GitHub-hosted label (never self-hosted: "
                           "the repository is public)")
            if wf in HOSTED_ONLY and not hosted_only(job):
                bad.append(f"{where}: hosted only (runs-on ubuntu-latest, no job if: a gate could skip it)")
    return bad


def routing() -> None:
    print("routing (GitHub-hosted only)")
    workflows = {p.name: yaml.safe_load(p.read_text()) for p in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    bad = routing_problems(workflows)
    expect(not bad, f"every workflow job runs GitHub-hosted and reads no routing variable {bad}")
    for wf in HOSTED_ONLY:
        expect(bool((workflows.get(wf) or {}).get("jobs")), f"hosted-only {wf} still exists with jobs")
    texts = {p.name: p.read_text() for p in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    named = sorted(n for n, t in texts.items() if re.search(r"runs-on:.*self-hosted|vars\.AP_RUN", t))
    expect(not named, f"no workflow file names a self-hosted runs-on or a routing variable, comments aside ({named})")
    missing = [(wf, j) for wf, j in PLANT_JOBS if j not in (workflows.get(wf, {}).get("jobs") or {})]
    expect(not missing, f"every planted class still names a job ({missing})")

    def planted(change) -> list[str]:
        w = copy.deepcopy(workflows)
        change(w)
        return routing_problems(w)
    for wf, job in PLANT_JOBS:
        for form, fields in SELF_HOSTED_FORMS.items():
            def plant(w, fields=fields):
                j = w[wf]["jobs"][job]
                if "steps" in fields:
                    j["steps"] = list(j.get("steps") or []) + fields["steps"]
                j.update({k: v for k, v in fields.items() if k != "steps"})
            r = planted(plant)
            expect(len(r) >= 1 and all(x.startswith(f"{wf} {job}:") for x in r), f"{wf} {job}: {form} fails ({r})")
    r = planted(lambda w: w["deploy.yml"].setdefault("env", {}).__setitem__("R", "${{ vars.AP_RUNS_ON }}"))
    expect(r == ["deploy.yml: reads ['AP_RUNS_ON'] outside its jobs (no workflow reads a runner routing variable)"],
           f"a workflow-level env reading AP_RUNS_ON fails ({r})")
    r = planted(lambda w: w["nightly.yml"]["jobs"]["s8"].__setitem__("uses", "other-org/repo/.github/workflows/x.yml@v1"))
    expect(len(r) == 1 and "nightly.yml s8: uses" in r[0], f"a call to another repository's workflow fails ({r})")
    r = planted(lambda w: w["nightly.yml"]["jobs"]["s8"].__setitem__("uses", "./.github/workflows/missing.yml"))
    expect(len(r) == 1 and "nightly.yml s8: uses" in r[0], f"a call to a workflow file that does not exist fails ({r})")
    r = planted(lambda w: w["leaks.yml"]["jobs"].__setitem__("planted", {"runs-on": "ubuntu-24.04", "steps": []}))
    expect(r == [], f"a plain hosted label passes ({r})")
    r = planted(lambda w: w["leaks.yml"]["jobs"].__setitem__("planted", {"runs-on": "macos-15", "steps": []}))
    expect(r == [], f"a hosted macOS label passes ({r})")
    r = planted(lambda w: w["watchdog.yml"]["jobs"]["watch"].__setitem__("if", "${{ github.event_name == 'schedule' }}"))
    expect(len(r) == 1 and "watchdog.yml watch: hosted only" in r[0], f"watchdog.yml: any job if fails ({r})")
    r = planted(lambda w: w["watchdog.yml"]["jobs"]["watch"].__setitem__("runs-on", "ubuntu-24.04"))
    expect(len(r) == 1 and "watchdog.yml watch: hosted only" in r[0], f"watchdog.yml: another label fails ({r})")

# A repository script named by a root-relative path; `$GITHUB_WORKSPACE/tools/...` and `../tools/...` do not match.
REPO_SCRIPT = re.compile(r"(?<![\w/$.-])(?:\./)?(?:tools|scripts|tests|\.github)/[\w./-]+")


def script_path_problems(workflows: dict[str, dict]) -> list[str]:
    """Steps whose working directory is not the repository root but whose `run:` names a root-relative script."""
    bad = []
    for wf, doc in sorted(workflows.items()):
        wd_wf = ((doc.get("defaults") or {}).get("run") or {}).get("working-directory")
        for name, job in (doc.get("jobs") or {}).items():
            wd_job = ((job.get("defaults") or {}).get("run") or {}).get("working-directory", wd_wf)
            for i, step in enumerate(job.get("steps") or []):
                wd = step.get("working-directory", wd_job)
                hits = REPO_SCRIPT.findall(str(step.get("run", "")))
                if wd not in (None, ".", "./") and hits:
                    bad.append(f"{wf} {name} step {i + 1} ({step.get('name', 'unnamed')}): runs in {wd} but calls "
                               f"{hits} relative to the root (use \"$GITHUB_WORKSPACE/...\" or working-directory: .)")
    return bad


def script_paths() -> None:
    print("script paths")
    workflows = {p.name: yaml.safe_load(p.read_text()) for p in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    bad = script_path_problems(workflows)
    expect(not bad, f"every root-relative script call runs from the repository root {bad}")

    def planted(wf: str, job: str, step: dict) -> list[str]:
        w = copy.deepcopy(workflows)
        w[wf]["jobs"][job]["steps"].append(step)
        return script_path_problems(w)
    r = planted("s8-metrics.yml", "test", {"name": "p", "run": SPEED})
    expect(len(r) == 1 and all("s8-metrics.yml test" in x for x in r), f"a root-relative script in a spike-directory job fails ({r})")
    r = planted("ci.yml", "check", {"name": "p", "working-directory": "spikes/x", "run": "scripts/mutate.sh --check"})
    expect(len(r) == 1 and all("ci.yml check" in x for x in r), f"a step-level working directory counts too ({r})")
    r = planted("s8-metrics.yml", "test", {"name": "p", "run": '"$GITHUB_WORKSPACE/' + SPEED + '"'})
    expect(r == [], f"$GITHUB_WORKSPACE/... is accepted in a spike-directory job ({r})")
    r = planted("s8-metrics.yml", "test", {"name": "p", "working-directory": ".", "run": SPEED})
    expect(r == [], f"working-directory: . is accepted ({r})")


def prune_case(d: Path) -> None:
    print("cache prune")
    t = d / "target"
    keep = ["debug/deps/libserde-0123456789abcdef.rlib", "debug/deps/libkernel_extra-0123456789abcdef.rlib",
            "debug/.fingerprint/serde-0123456789abcdef/x", "debug/build/ring-0123456789abcdef/out",
            # cargo 1.100's layout: build/<package>/<hash>/ (a dependency named like a member is kept)
            "debug/build/serde/0123456789abcdef/out/x", "debug/build/kernel-extra/0123456789abcdef/fingerprint"]
    drop = ["debug/deps/libkernel-0123456789abcdef.rlib", "debug/deps/kernel_api-0123456789abcdef",
            "debug/deps/server-fedcba9876543210.d", "debug/.fingerprint/kernel-api-0123456789abcdef/x",
            "debug/build/kernel-0123456789abcdef/out", "debug/incremental/k/x", "debug/server",
            "debug/build/kernel/0123456789abcdef/out/x", "debug/build/server/fedcba9876543210/fingerprint"]
    for rel in keep + drop:
        (t / rel).parent.mkdir(parents=True, exist_ok=True)
        (t / rel).write_text("x")
    prune.prune(t, {"kernel", "kernel-api", "kernel_api", "server"})
    expect(all((t / k).exists() for k in keep), "prune keeps dependency builds (also one named like a member)")
    left = [r for r in drop if (t / r).exists()]
    expect(not left, f"prune drops the workspace's own artifacts ({left})")
    new = [r for r in ("debug/build/kernel", "debug/build/server") if (t / r).exists()]
    expect(not new, f"prune drops a member's build/<package>/ directory, the layout of cargo 1.100 ({new})")


def concurrency_case() -> None:
    print("concurrency")
    ev = concurrency.evaluate
    ctx = {"github": {"event_name": "push", "ref": "refs/heads/main", "sha": "s"}, "inputs": {}}
    expect(ev("${{ !inputs.merge_sha }}", ctx) is True and ev("${{ inputs.merge_sha && 'x' || 'y' }}", ctx) == "y"
           and ev("a-${{ format('{0}-{1}', github.ref, github.sha) }}", ctx) == "a-refs/heads/main-s"
           and ev("${{ github.event_name == 'PUSH' }}", ctx) is True and ev(False, ctx) is False
           and ev("${{ startsWith(github.ref, 'REFS/heads') && !startsWith(github.ref, 'heads') }}", ctx) is True
           and ev("${{ contains(github.ref, 'MAIN') && !contains(github.ref, 'mainx') }}", ctx) is True,
           "the expression interpreter: !, && / || values, format(), startsWith(), contains(), case-insensitive ==, plain scalars")
    workflows = {p.name: yaml.safe_load(p.read_text()) for p in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    bad = concurrency.problems(workflows)
    expect(not bad, f"every workflow's concurrency: main latest only, pull requests cancel, merge queue per merge {bad}")

    import copy
    def planted(wf: str, change) -> list[str]:
        w = copy.deepcopy(workflows)
        change(w[wf]["concurrency"])
        return concurrency.problems(w)
    per_commit = "ci-${{ inputs.merge_sha && format('mq-{0}', inputs.merge_sha) || github.event_name == 'pull_request' && github.ref || format('{0}-{1}', github.ref, github.sha) }}"
    r = planted("ci.yml", lambda c: c.__setitem__("group", per_commit))
    expect(len(r) == 1 and "ci.yml: a push to main gets a group per commit" in r[0], f"planted: main group per sha fails ({r})")
    r = planted("ci.yml", lambda c: c.__setitem__("group", "ci-${{ github.ref }}-${{ github.run_id }}"))
    expect(any("ci.yml: a push to main gets a group per commit or run" in x for x in r), f"planted: main group per run id fails ({r})")
    r = planted("leaks.yml", lambda c: c.__setitem__("cancel-in-progress", "${{ github.event_name == 'push' }}"))
    expect(any("leaks.yml: a push to main cancels" in x for x in r) and any("leaks.yml: a newer push to a pull request" in x for x in r),
           f"planted: main cancelled and pull request not cancelled both fail ({r})")
    r = planted("s4-checks.yml", lambda c: c.__setitem__("cancel-in-progress", False))
    expect(r == ["s4-checks.yml: a newer push to a pull request does not cancel its older run"], f"planted: pull request not cancelled fails ({r})")
    r = planted("s4-checks.yml", lambda c: c.__setitem__("group", c["group"].replace("format('mq-{0}', inputs.merge_sha || github.sha)", "'mq'")))
    expect(r[:2] == ["s4-checks.yml: merge-queue runs are not one group per merge commit ('s4-checks-mq', 's4-checks-mq')",
                     "s4-checks.yml: merge group runs are not one group per group commit ('s4-checks-mq', 's4-checks-mq')"],
           f"planted: merge-queue group without the merge sha fails ({r})")
    r = planted("licences.yml", lambda c: c.__setitem__("group", "licences-${{ github.ref }}"))
    expect(any("licences.yml: merge-queue runs" in x for x in r), f"planted: one group for every run fails ({r})")
    w = copy.deepcopy(workflows)
    del w["ci.yml"]["concurrency"]
    r = concurrency.problems(w)
    expect(any(x.startswith("ci.yml:") for x in r),
           f"planted: a pull request workflow without a group fails ({r})")
    w = copy.deepcopy(workflows)
    w["planted-closed.yml"] = {"on": {"pull_request": {"types": ["closed"]}}, "jobs": {}}
    w["planted-sync.yml"] = {"on": {"pull_request": {"types": ["opened", "synchronize"]}}, "jobs": {}}
    r = concurrency.problems(w)
    expect(r == ["planted-sync.yml: pull_request runs but no concurrency group (a newer push would not cancel)"],
           f"a workflow run only when a pull request closes needs no group; one run on synchronize does ({r})")


SKILL_MAX_LINES = 60  # about one page: a skill is read whole on every use


def skills_case(root: Path = ROOT) -> list[str]:
    """Every .claude/skills/<name>/SKILL.md: frontmatter with `name: <name>` and a description, at most
    SKILL_MAX_LINES lines, and a row in CLAUDE.md's skills table. Returns the problems."""
    bad = []
    table = (root / "CLAUDE.md").read_text()
    for d in sorted(p for p in (root / ".claude/skills").iterdir() if p.is_dir()):
        f = d / "SKILL.md"
        text = f.read_text() if f.exists() else ""
        m = re.match(r"---\n(.*?)\n---\n", text, re.S)
        meta = yaml.safe_load(m.group(1)) if m else {}
        if not isinstance(meta, dict) or meta.get("name") != d.name or not str(meta.get("description", "")).strip():
            bad.append(f"{d.name}: SKILL.md needs frontmatter with name: {d.name} and a description")
        if len(text.splitlines()) > SKILL_MAX_LINES:
            bad.append(f"{d.name}: {len(text.splitlines())} lines, more than {SKILL_MAX_LINES} (about one page)")
        if f"| `{d.name}` |" not in table:
            bad.append(f"{d.name}: no row in CLAUDE.md's skills table")
    return bad


def skills_selftest(d: Path) -> None:
    print("skills")
    bad = skills_case()
    expect(not bad, f"every skill has frontmatter, fits a page and is listed in CLAUDE.md ({bad})")
    names = {p.name for p in (ROOT / ".claude/skills").iterdir() if p.is_dir()}
    want = {"lane-wake", "rebase-lane", "queue-triage", "orchestrator-handoff"}
    expect(want <= names, f"the process skills exist ({sorted(want - names)} missing)")
    root = d / "skills-planted"
    sk = root / ".claude/skills"
    for n in ("ok", "noname", "long", "unlisted"):
        (sk / n).mkdir(parents=True)
    (root / "CLAUDE.md").write_text("| `ok` | x |\n| `noname` | x |\n| `long` | x |\n")
    (sk / "ok/SKILL.md").write_text("---\nname: ok\ndescription: d\n---\nbody\n")
    (sk / "noname/SKILL.md").write_text("---\nname: other\ndescription: d\n---\nbody\n")
    (sk / "long/SKILL.md").write_text("---\nname: long\ndescription: d\n---\n" + "line\n" * SKILL_MAX_LINES)
    (sk / "unlisted/SKILL.md").write_text("---\nname: unlisted\ndescription: d\n---\nbody\n")
    got = skills_case(root)
    expect([b.split(":")[0] for b in got] == ["long", "noname", "unlisted"],
           f"planted: a wrong name, a skill longer than a page and an unlisted skill are each refused ({got})")


# Push runs on main (x-main-push-smoke): a merge-queue commit runs only the small `queued` job, because the queue ran
# every required check on that exact commit before it pushed it; every other push, pull request, dispatch and the
# queue's own test run (workflow_call, input merge_sha) runs the heavy jobs and not `queued`. The watchdog's main-red
# reads push runs, so a queue commit's run still ends green (a run with every job skipped would decide nothing).
MAIN_PUSH_HEAVY = {"ci.yml": ["check", "test"], "s4-checks.yml": ["check", "console", "tenants"]}


QUEUE_EMAIL = "41898282+github-actions[bot]@users.noreply.github.com"  # tools/merge-queue/config.toml committer_email


def _event(event: str, committer: str, message: str, merge_sha: str = "", email: str = QUEUE_EMAIL) -> dict:
    return {"github": {"event_name": event, "ref": "refs/heads/main", "sha": "s",
                       "event": {"head_commit": {"committer": {"name": committer, "email": email},
                                                 "message": message}}},
            "inputs": {"merge_sha": merge_sha} if merge_sha else {}}


def main_push_runs(workflows: dict[str, dict], ctx: dict) -> dict[str, list[str]]:
    """The jobs of MAIN_PUSH_HEAVY plus `queued` that each workflow would start for this event."""
    out = {}
    for wf, names in MAIN_PUSH_HEAVY.items():
        jobs = workflows[wf]["jobs"]
        def runs(job: dict) -> bool:
            cond = job.get("if", True)
            cond = cond if not isinstance(cond, str) or "${{" in cond else "${{ " + cond + " }}"
            return concurrency._truthy(concurrency.evaluate(cond, ctx))
        out[wf] = [n for n in names + ["queued"] if n in jobs and runs(jobs[n])]
    return out


def main_push_case() -> None:
    print("main push")
    workflows = {p.name: yaml.safe_load(p.read_text()) for p in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    full, smoke = dict(MAIN_PUSH_HEAVY), {wf: ["queued"] for wf in MAIN_PUSH_HEAVY}
    single = "Merge kt/scheme-overlay (30aed3d3bd43) via merge queue\n\nCo-Authored-By: a <a@example.test>"
    batch = "Merge a batch of 3 via merge queue: kt/a (0123456789ab), kv/b (0123456789ab), kb/c (0123456789ab)"
    r = main_push_runs(workflows, _event("push", "merge-queue", single))
    expect(r == smoke, f"a merge-queue commit pushed to main runs only `queued` ({r})")
    r = main_push_runs(workflows, _event("push", "merge-queue", batch))
    expect(r == smoke, f"a merge-queue batch pushed to main runs only `queued` ({r})")
    expect(all("queued" in main_push_runs(workflows, _event("push", "merge-queue", m))[wf] for m in (single, batch)
               for wf in MAIN_PUSH_HEAVY), "a queue commit's push run still starts `queued`, so main-red reads a verdict")
    steps = [st for wf in MAIN_PUSH_HEAVY for st in workflows[wf]["jobs"]["queued"]["steps"]]
    expect(all("uses" not in st and "${{" not in st.get("run", "") for st in steps),
           "`queued` checks out nothing and splices nothing into its script")
    cfg = (ROOT / "tools/merge-queue/config.toml").read_text()
    expect(f'committer_email = "{QUEUE_EMAIL}"' in cfg and 'committer_name = "merge-queue"' in cfg,
           "the gate's committer name and email are the queue's (tools/merge-queue/config.toml)")
    for what, ctx in [("a bot commit pushed to main", _event("push", "agency-kernel-bot[bot]", "G50: a change")),
                      ("a person's merge pushed to main", _event("push", "someone", single)),
                      ("a merge-queue commit without the queue's subject", _event("push", "merge-queue", "Fix main")),
                      ("the queue's name and subject with another email",
                       _event("push", "merge-queue", single, email="someone@example.test")),
                      ("a pull request", _event("pull_request", "merge-queue", single)),
                      ("the queue's own test run", _event("push", "merge-queue", single, merge_sha="m")),
                      ("a dispatch", _event("workflow_dispatch", "merge-queue", single))]:
        r = main_push_runs(workflows, ctx)
        expect(r == full, f"{what} runs every heavy job and not `queued` ({r})")

    def planted(wf: str, job: str, cond, ctx: dict) -> dict[str, list[str]]:
        w = copy.deepcopy(workflows)
        if cond is None:
            w[wf]["jobs"][job].pop("if")
        else:
            w[wf]["jobs"][job]["if"] = cond
        return main_push_runs(w, ctx)
    bot, queue = _event("push", "agency-kernel-bot[bot]", "G50: a change"), _event("push", "merge-queue", batch)
    r = planted("ci.yml", "test", "${{ github.event_name != 'push' }}", bot)
    expect(r["ci.yml"] == ["check"], f"planted: a test job that skips every push to main is caught ({r})")
    r = planted("s4-checks.yml", "tenants", None, queue)
    expect(r["s4-checks.yml"] == ["tenants", "queued"], f"planted: s4 tenants without the gate reruns a queue commit ({r})")
    r = planted("ci.yml", "queued", "${{ false }}", queue)
    expect(r["ci.yml"] == [], f"planted: a queue commit's run with no job left (decides nothing) is caught ({r})")


def queued_script_case() -> None:
    """`queued` (ci.yml, s4-checks.yml) against a fake GitHub API: it passes only for a commit with two parents (or N+1
    for the queue's "Merge a batch of N" commit) and the queue's merge-queue/tested status (success, set by
    github-actions[bot]), waiting for a status that comes late."""
    print("main push: `queued` checks the queue's evidence")
    import http.server
    import threading
    workflows = {wf: yaml.safe_load((ROOT / ".github/workflows" / wf).read_text()) for wf in MAIN_PUSH_HEAVY}
    scripts = {wf: [st["run"] for st in w["jobs"]["queued"]["steps"] if "run" in st] for wf, w in workflows.items()}
    expect(len({tuple(v) for v in scripts.values()}) == 1 and all(len(v) == 1 for v in scripts.values()),
           "ci.yml and s4-checks.yml run the same one-step `queued` check")
    perms = {wf: w["jobs"]["queued"].get("permissions") for wf, w in workflows.items()}
    expect(all(p == {"contents": "read", "statuses": "read"} for p in perms.values()),
           f"`queued` reads statuses and nothing more ({perms})")
    good = {"context": "merge-queue/tested", "state": "success", "creator": {"login": "github-actions[bot]"},
            "target_url": "https://run.example.test/1"}
    world = {}  # sha -> (parents, statuses, seconds before the statuses appear, commit message)

    class H(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            m = re.fullmatch(r"/repos/o/r/commits/([0-9a-z]+)(/statuses\?per_page=100)?", self.path)
            parents, statuses, late, msg = world[m.group(1)]
            if m.group(2):
                body = statuses if time.monotonic() >= late else []
            else:
                body = {"parents": [{"sha": str(i)} for i in range(parents)], "commit": {"message": msg}}
            data = json.dumps(body).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *a):
            pass
    srv = http.server.HTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()

    single = "Merge kid/x (1234567890ab) via merge queue"
    batch3 = "Merge a batch of 3 via merge queue: a/x (1), b/y (2), c/z (3)"

    def run(script: str, sha: str, parents: int, statuses: list, late: float = 0.0,
            msg: str = single) -> subprocess.CompletedProcess:
        world[sha] = (parents, statuses, time.monotonic() + late, msg)
        env = {**os.environ, "GITHUB_API_URL": f"http://127.0.0.1:{srv.server_port}", "TOKEN": "t", "REPO": "o/r",
               "SHA": sha, "QUEUED_WAIT": "1.5"}
        return subprocess.run(["bash", "-e", "-c", script], capture_output=True, text=True, env=env, timeout=60)
    for wf, (script,) in scripts.items():
        p = run(script, "a1", 2, [good])
        expect(p.returncode == 0 and "was tested by the merge queue" in p.stdout,
               f"{wf}: a queue merge with its tested mark passes ({p.returncode}: {p.stderr.strip()[-160:]})")
        p = run(script, "a2", 2, [good], late=0.6)
        expect(p.returncode == 0, f"{wf}: a mark that comes a moment after the push is waited for ({p.stderr.strip()[-160:]})")
        p = run(script, "a3", 4, [good], msg=batch3)
        expect(p.returncode == 0 and "was tested by the merge queue" in p.stdout,
               f"{wf}: the queue's batch of 3 (4 parents) with its tested mark passes ({p.returncode}: {p.stderr.strip()[-160:]})")
        for what, sha, parents, statuses, msg in [
                ("a forged commit with one parent", "b1", 1, [good], single),
                ("a forged merge with no tested mark", "b2", 2, [], single),
                ("a mark set by another account", "b3", 2, [{**good, "creator": {"login": "agency-kernel-bot[bot]"}}], single),
                ("a mark that is not success", "b4", 2, [{**good, "state": "failure"}], single),
                ("another context's success", "b5", 2, [{**good, "context": "ci"}], single),
                ("a single merge with 4 parents", "b6", 4, [good], single),
                ("a batch of 3 with 3 parents", "b7", 3, [good], batch3),
                ("a batch of 0", "b8", 1, [good], "Merge a batch of 0 via merge queue: ")]:
            p = run(script, sha, parents, statuses, msg=msg)
            expect(p.returncode != 0 and "looks like a merge-queue commit" in p.stderr,
                   f"{wf}: {what} fails `queued`, so main goes red ({p.returncode}: {p.stderr.strip()[-120:]})")
    srv.shutdown()


def registry_case(d: Path) -> None:
    print("mutation registry")
    hook = (ROOT / ".githooks/pre-commit").read_text()
    expect("tools/leak-check/check.py --staged" in hook and "scripts/mutate.sh --check" in hook,
           "pre-commit runs the leak check and scripts/mutate.sh --check")
    expect("tools/licences/gate.py --skip-cargo --skip-npm" in hook and "^\\.github/(workflows|actions)/" in hook,
           "pre-commit runs the licence gate's actions check when a workflow or action is staged")
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
    steps = [s for s in ci["jobs"]["check"]["steps"] if str(s.get("run", "")).strip() == "scripts/mutate.sh --check"]
    expect(len(steps) == 1 and "if" not in steps[0], "ci.yml check: scripts/mutate.sh --check runs on every change")
    entries = registry.load(ROOT / "tests/mutations.d")
    # `fails_with` is an extended regex; a contract's version changes on every bump, so the entry names any version.
    pinned = [e["id"] for e in entries if re.search(r"contract v\d", str(e.get("fails_with", "")))]
    expect(not pinned, f"no fails_with pins a contract version (use 'contract v[0-9]+ ...'): {pinned}")
    m = re.compile(r"contract v[0-9]+ changed without a version bump")
    expect(bool(m.search("contract v1 changed without a version bump")) and bool(m.search("contract v2 changed without a version bump")),
           "'contract v[0-9]+ ...' matches the message for v1 and v2")
    good = subprocess.run([str(ROOT / "scripts/mutate.sh"), "--check"], cwd=ROOT, capture_output=True, text=True)
    expect(good.returncode == 0, f"the registry applies to the tree ({good.stdout.strip().splitlines()[-1:]})")
    stale = {"format": "mutations/1", "mutations": copy.deepcopy(entries)}
    stale["mutations"][0]["search"] += " planted-stale-text"
    planted = d / "stale-mutations.yaml"
    planted.write_text(yaml.safe_dump(stale, sort_keys=False, allow_unicode=True))
    env = {**os.environ, "MUTATE_LIST": str(planted)}
    bad = subprocess.run([str(ROOT / "scripts/mutate.sh"), "--check"], cwd=ROOT, capture_output=True, text=True, env=env)
    want = f"{stale['mutations'][0]['id']}: search text occurs 0 times"
    expect(bad.returncode != 0 and want in bad.stdout + bad.stderr,
           f"--check refuses a stale entry (exit {bad.returncode}, wants '{want}')")
    fails_with_case(d, entries)
    zero_tests_case(d, entries)


def zero_tests_case(d: Path, entries: list[dict]) -> None:
    """scripts/mutate.sh refuses a run whose test runners report that no test ran (x-mutate-zero-tests): a filter or
    a missing feature that selects nothing passes whatever the mutation did. Planted entries built from a real one,
    so only `run` differs. Node runs are real (small test files here, no build): node reports a file in which no
    test ran as one passing test named after the file, in TAP and in spec. Cargo's summary is printed as cargo
    writes it, so nothing is built."""
    print("mutation runner: a run of no test")
    base = copy.deepcopy(next(e for e in entries if not e.get("needs") and not e.get("dir")))
    nd = d / "zero-node"
    nd.mkdir(exist_ok=True)
    (nd / "two.test.mjs").write_text("import test from 'node:test';\ntest('one', () => {});\ntest('two', () => {});\n")
    (nd / "none.test.mjs").write_text("// no test in this file\n")
    two, none = shlex.quote(str(nd / "two.test.mjs")), shlex.quote(str(nd / "none.test.mjs"))

    def run(name: str, cmd: str, baseline: bool) -> subprocess.CompletedProcess:
        m = copy.deepcopy(base)
        m["id"], m["fails_with"], m["run"] = f"planted-{name}", f"planted {name} wall's own message", cmd
        f = d / f"zero-{name}.yaml"
        f.write_text(yaml.safe_dump({"format": "mutations/1", "mutations": [m]}, sort_keys=False, allow_unicode=True))
        args = [str(ROOT / "scripts/mutate.sh"), "--jobs", "1"] + ([] if baseline else ["--no-baseline"])
        return subprocess.run(args, cwd=ROOT, capture_output=True, text=True,
                              env={**os.environ, "MUTATE_LIST": str(f)})

    cargo0 = "printf 'running 0 tests\\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out\\n'"
    for name, cmd, baseline, want in [
        ("cargo-mutated", cargo0, False, "ran no test (a filter or feature that selects nothing?)"),
        ("cargo-baseline", cargo0, True, "baseline ran no test (a filter or feature that selects nothing?)"),
        ("node-tap-filter", f"node --test --test-reporter=tap --test-name-pattern='no such test' {two}", False,
         "ran no test (a filter or feature that selects nothing?)"),
        ("node-spec-filter", f"node --test --test-reporter=spec --test-name-pattern='no such test' {two}", False,
         "ran no test (a filter or feature that selects nothing?)"),
        ("node-spec-no-test", f"node --test --test-reporter=spec {none}", False,
         "ran no test (a filter or feature that selects nothing?)"),
        ("node-tap-baseline", f"node --test --test-reporter=tap --test-name-pattern='no such test' {two}", True,
         "baseline ran no test (a filter or feature that selects nothing?)"),
    ]:
        r = run(name, cmd, baseline)
        expect(r.returncode != 0 and want in r.stdout and f"planted-{name} {base['rule']} no-tests" in r.stdout,
               f"a run of no test is refused ({name}: exit {r.returncode}, {r.stdout.strip().splitlines()[-3:]})")
    # A run that did test and passed is a surviving mutation, as before, not a run of no test: one cargo test, a
    # node test picked by its name (in both reporters), and one picked next to a file in which none ran.
    for name, cmd in [
        ("cargo-one", "printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\\n'"),
        ("node-tap-one", f"node --test --test-reporter=tap --test-name-pattern=one {two}"),
        ("node-spec-one", f"node --test --test-reporter=spec --test-name-pattern=one {two}"),
        ("node-one-and-none", f"node --test --test-reporter=tap --test-name-pattern=one {two} {none}"),
    ]:
        r = run(name, cmd, False)
        expect(r.returncode != 0 and "SURVIVED" in r.stdout and "no-tests" not in r.stdout,
               f"a passing run that tested is a survivor ({name}: exit {r.returncode}, {r.stdout.strip().splitlines()[-3:]})")


def fails_with_case(d: Path, entries: list[dict]) -> None:
    """scripts/mutate.sh --check refuses a generic or shared fails_with (tools/mutations/fails_with.py): planted
    registries built from a real entry, so only fails_with differs; each refusal is matched on its own message."""
    print("mutation registry: fails_with")
    import fails_with  # noqa: E402  (tools/mutations, on the path with registry)

    base = copy.deepcopy(next(e for e in entries if e["id"] not in set().union(*fails_with.load_allow().values())))

    def check(name: str, fws: list[str], ids: list[str] | None = None) -> subprocess.CompletedProcess:
        ms = []
        for i, fw in enumerate(fws):
            m = copy.deepcopy(base)
            m["id"], m["fails_with"] = (ids or [f"planted-{name}-{i}" for i in range(len(fws))])[i], fw
            ms.append(m)
        f = d / f"fails-with-{name}.yaml"
        f.write_text(yaml.safe_dump({"format": "mutations/1", "mutations": ms}, sort_keys=False, allow_unicode=True))
        return subprocess.run([str(ROOT / "scripts/mutate.sh"), "--check"], cwd=ROOT, capture_output=True, text=True,
                              env={**os.environ, "MUTATE_LIST": str(f)})

    r = check("specific", ["a planted wall's own message", "another planted wall's own message"])
    expect(r.returncode == 0, f"two distinct specific fails_with pass ({r.stdout.strip().splitlines()[-1:]})")
    # Specific texts that only contain a refused word or a status: the wall's name, a status inside its own message.
    for name, fw in [("refused-named", "a ref to an archived item should be refused"),
                     ("unwrap-named", "unwrap_err on the archived ref"),
                     ("status-named", "a second booking of the slot is refused with 409"),
                     ("status-and-code", "409 slot\\.taken"),
                     ("status-in-path", "/v1/rooms/409/book refused")]:
        r = check(name, [fw])
        expect(r.returncode == 0, f"the specific fails_with /{fw}/ passes ({r.stdout.strip().splitlines()[:1]})")
    for name, fw, want in [
        ("eq", "left == right", "matches the generic line 'assertion `left == right` failed'"),
        ("ne", "left != right", "matches the generic line 'assertion `left != right` failed'"),
        ("value", "right: ", "matches the generic line ' right: 1'"),
        ("alternation", "a planted wall's own message|left == right", "matches the generic line 'assertion `left == right` failed'"),
        ("group", "(the wall's message|panicked)", "matches the generic line \"thread 'tests::x' panicked"),
        ("node", "not ok [0-9]+ -", "matches the generic line 'not ok 1 - x'"),
        ("empty-branch", "the wall's message|", "matches the generic line"),
        ("bad-regex", "the wall's (message", "is not a pattern grep -E accepts"),
        ("refused", "should be refused", "matches the generic line 'should be refused'"),
        ("unwrap-err-panic", "called `Result::unwrap_err\\(\\)` on an `Ok` value",
         "matches the generic line 'called `Result::unwrap_err()` on an `Ok` value'"),
        ("unwrap-panic", "called `Result::unwrap\\(\\)` on an `Err` value",
         "matches the generic line 'called `Result::unwrap()` on an `Err` value'"),
        ("option-panic", "called `Option::unwrap\\(\\)` on a `None` value",
         "matches the generic line 'called `Option::unwrap()` on a `None` value'"),
        ("unwrap-err", "unwrap_err", "matches the generic line 'called `Result::unwrap_err()` on an `Ok` value'"),
        ("status-route", "a planted wall's own message|/move: 409", "has the alternative '/move: 409', which is only an HTTP status"),
        ("status-method", "POST /v1/occurrences: 409", "has the alternative 'POST /v1/occurrences: 409', which is only an HTTP status"),
        ("status-bare", "403|access\\.forbidden", "has the alternative '403', which is only an HTTP status"),
        ("status-group", "^(the wall's message|status 409 Conflict)$", "has the alternative 'status 409 Conflict', which is only an HTTP status"),
    ]:
        r = check(name, [fw])
        expect(r.returncode != 0 and f"planted-{name}-0 (fails-with-{name}.yaml): fails_with /{fw}/ {want}" in r.stdout,
               f"--check refuses the generic fails_with /{fw}/ (exit {r.returncode}: {r.stdout.strip().splitlines()[:1]})")
    r = check("shared", ["one planted message", "one planted message"])
    expect(r.returncode != 0 and "planted-shared-0, planted-shared-1: fails_with /one planted message/ is shared with each other" in r.stdout,
           f"--check refuses two entries with the same fails_with ({r.stdout.strip().splitlines()[:1]})")
    allow = fails_with.load_allow()
    old_shared = next(iter(sorted(allow["shared"])))
    old_fw = next(e["fails_with"] for e in entries if e["id"] == old_shared)
    r = check("joins-old", [old_fw, old_fw], ids=[old_shared, "planted-joins-old"])
    expect(r.returncode != 0 and f"planted-joins-old: fails_with /{old_fw}/ is shared with {old_shared}" in r.stdout,
           f"a new entry reusing a listed entry's fails_with is refused ({r.stdout.strip().splitlines()[:1]})")
    # The real list only shrinks (it may hold no generic id), so a listed generic id is planted in a synthetic list.
    planted = {"generic": {"planted-old"}, "shared": set()}
    fixed = fails_with.problems([(Path("x.yaml"), {"id": "planted-old", "fails_with": "a fixed wall's own message"})],
                                planted, whole=False)
    expect(fixed == ["planted-old: listed under `generic` in fails_with_allow.yaml but no longer breaks that rule (or is gone): remove it from the list"],
           f"a listed generic entry that was fixed must leave the list ({fixed})")
    still = fails_with.problems([(Path("x.yaml"), {"id": "planted-old", "fails_with": "left == right"})], planted, whole=False)
    expect(still == [], f"a listed older generic entry still passes ({still})")
    by_fw: dict[str, list[str]] = {}
    for e in entries:
        if e["id"] in allow["shared"]:
            by_fw.setdefault(e["fails_with"], []).append(e["id"])
    pair = next(ids[:2] for ids in by_fw.values() if len(ids) >= 2)
    pair_fw = next(e["fails_with"] for e in entries if e["id"] == pair[0])
    r = check("old-shared", [pair_fw, pair_fw], ids=pair)
    expect(r.returncode == 0, f"a listed older shared pair still passes ({r.stdout.strip().splitlines()[-1:]})")
    r = check("fixed", ["a fixed wall's own message"], ids=[pair[0]])
    expect(r.returncode != 0 and f"{pair[0]}: listed under `shared` in fails_with_allow.yaml but no longer breaks" in r.stdout,
           f"a listed shared entry that was fixed must leave the list ({r.stdout.strip().splitlines()[:1]})")
    whole = fails_with.problems(registry.load_with_source(ROOT / "tests/mutations.d"),
                                {"generic": allow["generic"] | {"planted-gone"}, "shared": allow["shared"]}, whole=True)
    expect(whole == ["planted-gone: listed under `generic` in fails_with_allow.yaml but no longer breaks that rule (or is gone): remove it from the list"],
           f"a listed id gone from the registry is refused ({whole})")


NEXTEST = "tools/ci/nextest.sh"


def crate_scope_case(d: Path) -> None:
    """Changed-crate tests (p-changed-crate-tests): a pull request whose changes all sit in crates/<name>/ tests those
    crates, their dependents and fitness; anything else, and every non-pull-request run, tests everything."""
    print("changed-crate tests")
    files = {"crates/a/Cargo.toml": '[package]\nname = "a"\n', "crates/a/src/lib.rs": "a\n",
             "crates/b/Cargo.toml": '[package]\nname = "b"\n', "crates/b/src/lib.rs": "b\n"}
    repo, main = merge_with(d, "crates", files)
    r = run(repo, "pull_request")
    expect(r.get("crates") == "a b", f"a pull request that changes only crates/a and crates/b: crates 'a b' ({r})")
    for what, extra in [("a pack file", {"packs/p/x.yaml": "x\n"}), ("Cargo.lock", {"Cargo.lock": "x\n"}),
                        ("a root test fixture", {"tests/packs/f.yaml": "x\n"}),
                        ("a folder under crates/ with no Cargo.toml", {"crates/zz/x.rs": "x\n"})]:
        rp, _ = merge_with(d, f"crates-{len(list(d.iterdir()))}", {**files, **extra})
        r = run(rp, "pull_request")
        expect(r.get("crates") == "all", f"{what} in the change: every test ({r.get('crates')})")
    rp, _ = merge_with(d, "crates-doc", {"crates/a/Cargo.toml": '[package]\nname = "a"\n', "crates/a/README.md": "x\n",
                                          "docs/x.md": "x\n"})
    r = run(rp, "pull_request")
    expect(r.get("crates") == "a", f"documents do not widen the scope ({r.get('crates')})")
    rp, _ = merge_with(d, "crates-books", {**files, "docs/lessons.d/x.md": "x\n", "tests/mutations.d/x.yaml": "x\n",
                                            "tools/x.py": "x\n", ".github/workflows/x.yml": "x\n", "spikes/s/x.ts": "x\n"})
    r = run(rp, "pull_request")
    expect(r.get("crates") == "a b fitness", f"bookkeeping files only fitness reads add fitness, not every crate "
           f"({r.get('crates')})")
    for what, extra, want in [("a contract document", {"docs/contract-v1.md": "x\n"}, "fitness manifest"),
                              ("a frozen contract file", {"contracts/v1/http.json": "x\n"}, "fitness server"),
                              ("config/env.yaml", {"config/env.yaml": "x\n"}, "fitness server")]:
        rp, _ = merge_with(d, f"crates-{len(list(d.iterdir()))}", extra)
        r = run(rp, "pull_request")
        expect(r.get("rust") == "true", f"{what} alone is read by tests: built ({r.get('rust')})")
        expect(r.get("crates") == want, f"{what} alone: its Rust readers and fitness ({r.get('crates')})")
    sys.path.insert(0, str(HERE))
    import changes as ch
    unlisted = ch.unlisted_readers()
    expect(not unlisted, f"every crate whose tests name a CRATE_READERS path is listed for it ({unlisted[:5]})")
    fake = d / "readers"
    (fake / "crates/kernel/tests").mkdir(parents=True)
    (fake / "crates/kernel/tests/t.rs").write_text('// "tools/x" in a comment\nlet f = root.join("tools/lanes/x.py");\n')
    got = ch.unlisted_readers(fake)
    expect(len(got) == 1 and "tools/lanes/x.py" in got[0],
           f"a non-fitness test that reads under tools/ is named; comments are not ({got})")
    r = run(repo, "push", main)
    expect(r.get("crates") == "all", f"the queue's merge run (--base) tests everything ({r.get('crates')})")
    for ev in ("push", "workflow_dispatch"):
        expect(run(repo, ev).get("crates") == "all", f"a {ev} tests everything")

    meta = {"packages": [
        {"name": n, "manifest_path": f"/w/crates/{n}/Cargo.toml",
         "dependencies": [{"name": x, "path": f"/w/crates/{x}"} for x in deps] + [{"name": "serde"}]}
        for n, deps in {"a": [], "b": ["a"], "c": ["b"], "d": [], "fitness": ["a"]}.items()]}
    mf = d / "meta.json"
    mf.write_text(json.dumps(meta))

    def scope(crates: str, metadata: Path = mf) -> str:
        p = subprocess.run([sys.executable, str(HERE / "test_scope.py"), "--crates", crates, "--metadata",
                            str(metadata)], capture_output=True, text=True)
        return p.stdout.strip().removeprefix("args=")
    expect(scope("a") == "-p a -p b -p c -p fitness", f"a changed crate brings every crate that depends on it, "
           f"directly or not, and fitness ({scope('a')})")
    expect(scope("d") == "-p d -p fitness", f"a crate nothing depends on: itself and fitness ({scope('d')})")
    for crates in ("all", "nope", ""):
        expect(scope(crates) == "--workspace", f"crates {crates!r}: every test")
    bad = d / "bad.json"
    bad.write_text("{")
    expect(scope("a", bad) == "--workspace", "metadata that cannot be read: every test")
    if shutil.which("cargo"):
        p = subprocess.run([sys.executable, str(HERE / "test_scope.py"), "--crates", "kernel"], cwd=ROOT,
                           capture_output=True, text=True, env={k: v for k, v in os.environ.items() if k != "GITHUB_OUTPUT"})
        expect(p.stdout.strip() == "args=-p fitness -p kernel -p server",
               f"on this workspace, a kernel change tests kernel, server and fitness ({p.stdout.strip()})")
        sys.path.insert(0, str(HERE))
        import test_scope
        meta = json.loads(subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT,
                                         capture_output=True, text=True, check=True).stdout)
        ws = test_scope.workspace(meta)
        cwd = os.getcwd()
        os.chdir(ROOT)
        try:
            differ = {c: d for c in sorted(ws) if (d := test_scope.features_differ(test_scope.scope(c, ws)))}
        finally:
            os.chdir(cwd)
        import contextlib, io
        real, buf = test_scope.features, io.StringIO()
        test_scope.features = lambda args: {"dep v1|a,b"} if args == "--workspace" else {"dep v1|a"}
        try:
            os.chdir(ROOT)
            env_out = os.environ.pop("GITHUB_OUTPUT", None)
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(io.StringIO()):
                test_scope.main(["--crates", "kernel"])
        finally:
            test_scope.features = real
            os.chdir(cwd)
            if env_out is not None:
                os.environ["GITHUB_OUTPUT"] = env_out
        expect(buf.getvalue().strip() == "args=--workspace",
               f"a narrowed scope with other dependency features than the workspace falls back to --workspace "
               f"({buf.getvalue().strip()})")
        expect(not differ, f"every narrowed scope of this workspace resolves the workspace's dependency features "
               f"(else it rebuilds them against the cache; crates/fitness/Cargo.toml num-traits): {differ}")
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
    steps = ci["jobs"]["test"]["steps"]
    sc = next((st for st in steps if st.get("id") == "scope"), {})
    tests = next(st for st in steps if str(st.get("name", "")).startswith("tests ("))
    expect("tools/ci/test_scope.py" in sc.get("run", "") and sc.get("env", {}).get("CRATES") ==
           "${{ steps.changes.outputs.crates }}", "ci.yml test: the scope step reads changes.py's crates")
    expect("cargo test $TEST_ARGS)" in tests["run"] and "steps.scope.outputs.args" in tests["env"].get("TEST_ARGS", "")
           and "tools/ci/nextest.sh archive" in tests["run"],
           "ci.yml test: a pull request runs `cargo test $TEST_ARGS`; the queue's merge run still archives every test")


# The fake archives' tests (nextest list JSON): a few slow ones, so the plan by time has something to balance.
FAKE_TESTS = {
    "default": {"kernel": ["a", "b", "c"], "server::x": ["d", "ignored_one"]},
    "all": {"kernel": ["a", "b", "c", "e"], "server::x": ["d", "slow1", "slow2", "slow3"], "server::y": ["f", "g"]},
}
FAKE_TIMES = "all\tserver::x\tslow1\t100\nall\tserver::x\tslow2\t90\nall\tserver::x\tslow3\t80\nall\tkernel\ta\t5\n"


def fake_list(archive: str) -> str:
    suites = {b: {"binary-id": b, "testcases": {n: {"ignored": n.startswith("ignored")} for n in names}}
              for b, names in FAKE_TESTS[archive].items()}
    return json.dumps({"rust-suites": suites})


def nextest_run(d: Path, name: str, args: list[str], fail_on: str = "") -> tuple[int, list[str]]:
    """Runs nextest.sh with a fake cargo-nextest that logs its arguments, answers `list` with FAKE_TESTS, and fails
    its runs of archives named `fail_on`."""
    case = d / "nextest" / name
    bin_dir = case / "bin"
    bin_dir.mkdir(parents=True)
    log = case / "calls"
    for a in FAKE_TESTS:
        (case / f"{a}.json").write_text(fake_list(a))
    (case / "times.txt").write_text(FAKE_TIMES)
    fail = f'case "$*" in *{fail_on}*) exit 100;; esac' if fail_on else ""
    listing = (f'if [ "$2" = list ]; then case "$*" in *default.tar.zst*) cat "{case}/default.json";; '
               f'*) cat "{case}/all.json";; esac; exit 0; fi')
    fake(bin_dir, "cargo-nextest", f'echo "db=${{KERNEL_TEST_DB:-none}} $*" >> "{log}"\n{listing}\n{fail}')
    env = {**os.environ, "PATH": f"{bin_dir}:{os.environ['PATH']}", "KERNEL_TEST_DB": "pg", "KERNEL_REQUIRE_DB": "1",
           "TEST_TIMES": str(case / "times.txt")}
    p = subprocess.run(["bash", str(ROOT / NEXTEST), *args], capture_output=True, text=True, env=env, cwd=case)
    return p.returncode, log.read_text().splitlines() if log.exists() else []


def nextest_case(d: Path) -> None:
    """Tests in shards: every test of both archives runs in exactly one shard, the database only for --all-features."""
    print("tests in shards (nextest)")
    rc, calls = nextest_run(d, "shard", ["run", "/a", "2", "4"])
    lists = [c for c in calls if " nextest list " in c]
    runs = [c for c in calls if " nextest run " in c]
    expect(rc == 0 and len(lists) == 2 and len(runs) == 2, f"run 2 of 4: both archives listed, then two runs ({calls})")
    if len(runs) == 2:
        expect(runs[0].startswith("db=none ") and "/a/default.tar.zst" in runs[0],
               "run: the default archive first, without the database")
        expect(runs[1].startswith("db=pg ") and "/a/all.tar.zst" in runs[1],
               "run: then the --all-features archive, with the database")
        expect(all(" -E " in c and "--workspace-remap ." in c and "--no-fail-fast" in c and "--partition" not in c
                   for c in runs), "run: each archive runs the shard's own tests (-E), remapped to the checkout, "
               "without fail-fast")
        expect(all("--extract-to . --extract-overwrite" in c for c in calls),
               "run: each archive is extracted into the checkout (env!(\"CARGO_BIN_EXE_server\") is a compile-time path)")
    # Every test of both archives in exactly one of the shards, the ignored one in none (kgap-shard-plan-1).
    for n in (1, 3, 4, 14):
        named: list[tuple[str, str, str]] = []
        for i in range(1, n + 1):
            _, calls = nextest_run(d, f"cover-{n}-{i}", ["run", "/a", str(i), str(n)])
            for c in calls:
                if " nextest run " not in c:
                    continue
                archive = "default" if "default.tar.zst" in c else "all"
                for b, tests in re.findall(r"\(binary_id\(=([^)]+)\) & \(((?:test\(=[^)]+\)(?: \| )?)+)\)\)", c):
                    named += [(archive, b, x) for x in re.findall(r"test\(=([^)]+)\)", tests)]
        want = sorted((a, b, x) for a, bins in FAKE_TESTS.items() for b, xs in bins.items() for x in xs
                      if not x.startswith("ignored"))
        expect(sorted(named) == want, f"run 1..{n} of {n}: every test in exactly one shard ({sorted(named)} != {want})")
    # By time: the three slow tests go to three different shards (hash by name could put them in one).
    spec = importlib.util.spec_from_file_location("shard_plan", ROOT / "tools/ci/shard_plan.py")
    sp = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(sp)
    tests = [("all", "server::x", f"slow{k}") for k in (1, 2, 3)] + [("all", "kernel", c) for c in "abcdefgh"]
    shards = sp.plan(tests, {t: 100.0 - k for k, t in enumerate(tests[:3])} | {t: 1.0 for t in tests[3:]}, 3)
    slow = [sum(1 for t in s if t[2].startswith("slow")) for s in shards]
    loads = [len(s) for s in shards]
    expect(slow == [1, 1, 1] and max(loads) - min(loads) <= 1,
           f"plan: slowest first on the least loaded shard, one slow test per shard ({slow}, {loads})")
    unknown = sp.plan([("all", "k", "new")] + tests[:3], {t: 10.0 for t in tests[:3]}, 2)
    expect(sorted(len(s) for s in unknown) == [2, 2], f"plan: a test without a time counts as the median ({unknown})")
    times = sp.read_times(ROOT / "tools/ci/test-times.txt")
    expect(len(times) > 100 and {k[0] for k in times} == {"default", "all"} and all(v >= 0 for v in times.values()),
           f"tools/ci/test-times.txt: measured times of both archives ({len(times)} tests)")
    # smoke: shard mode on the build job, with its target/ moved aside and put back.
    case = d / "nextest" / "smoke-target"
    case.mkdir(parents=True)
    (case / "target").mkdir()
    (case / "target" / "keep").write_text("build\n")
    bin_dir = case / "bin"
    bin_dir.mkdir()
    fake(bin_dir, "cargo-nextest", f'echo "$* target={{$([ -d target ] && echo present || echo absent)}}" >> "{case / "calls"}"')
    env = {**os.environ, "PATH": f"{bin_dir}:{os.environ['PATH']}"}
    p = subprocess.run(["bash", str(ROOT / NEXTEST), "smoke", "/a"], capture_output=True, text=True, env=env, cwd=case)
    calls = (case / "calls").read_text().splitlines() if (case / "calls").exists() else []
    expect(p.returncode == 0 and len(calls) == 1 and "/a/all.tar.zst" in calls[0] and "binary(startup)" in calls[0]
           and "--extract-to . --extract-overwrite" in calls[0] and "target={absent}" in calls[0]
           and (case / "target" / "keep").read_text() == "build\n",
           f"smoke: the startup tests from the --all-features archive with no target/, then target/ is back ({calls})")
    all_run = next((st.get("run", "") for st in yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
                    ["jobs"].get("test-archive-all", {}).get("steps", []) if f"{NEXTEST} archive" in st.get("run", "")), "")
    expect(f'{NEXTEST} smoke "$RUNNER_TEMP/nextest"' in all_run,
           "ci.yml test-archive-all: the merge run checks shard mode (smoke) before the shards download the archives")
    # archive <dir> default|all builds one archive and its doctests; without the word, both (kgap-archive-split-1).
    for which, want in (("default", ["default.tar.zst", "--doc"]), ("all", ["all.tar.zst", "--all-features --doc"]),
                        (None, ["default.tar.zst", "--doc", "all.tar.zst", "--all-features --doc"])):
        case = d / "nextest" / f"archive-{which}"
        (case / "bin").mkdir(parents=True)
        fake(case / "bin", "cargo", f'echo "$*" >> "{case / "calls"}"')
        p = subprocess.run(["bash", str(ROOT / NEXTEST), "archive", str(case / "out"), *([which] if which else [])],
                           capture_output=True, text=True, cwd=case,
                           env={**os.environ, "PATH": f"{case / 'bin'}:{os.environ['PATH']}"})
        calls = (case / "calls").read_text().splitlines() if (case / "calls").exists() else []
        got = [("all.tar.zst" if "all.tar.zst" in c else "default.tar.zst") if "archive-file" in c
               else ("--all-features --doc" if "--all-features" in c else "--doc") for c in calls]
        expect(p.returncode == 0 and got == want, f"archive {which or '(both)'}: builds {want} ({calls})")
    p = subprocess.run(["bash", str(ROOT / NEXTEST), "archive", "/a", "neither"], capture_output=True, text=True)
    expect(p.returncode == 64, "archive <dir> neither: refused")
    rc, calls = nextest_run(d, "red-default", ["run", "/a", "1", "4"], fail_on="default.tar.zst")
    ran = [c for c in calls if " nextest run " in c]
    expect(rc != 0 and len(ran) == 2, f"run: a red default half fails the shard and the --all-features half still runs ({rc}, {len(ran)})")
    rc, calls = nextest_run(d, "red-all", ["run", "/a", "4", "4"], fail_on="all.tar.zst")
    expect(rc != 0, "run: a red --all-features half fails the shard")
    for bad in (["run", "/a", "5", "4"], ["run", "/a", "0", "4"], ["run", "/a", "x", "4"], ["run", "/a", "1"]):
        rc, calls = nextest_run(d, "bad" + "-".join(bad[2:]), bad)
        expect(rc == 64 and not calls, f"run {' '.join(bad[1:])}: refused, nothing runs")
    text = (ROOT / NEXTEST).read_text()
    expect(re.search(r"^NEXTEST_SHA256=[0-9a-f]{64}$", text, re.M) is not None and "sha256sum -c" in text,
           "install: the pinned release is checked against its sha256 before it is unpacked")
    arch = text[text.index("archive() {"):text.index("run() {")]
    expect('--workspace --archive-file "$dir/default.tar.zst"' in arch
           and '--workspace --all-features --archive-file "$dir/all.tar.zst"' in arch,
           "archive: both builds, default (no testkit) and --all-features")
    expect("--doc" in arch and "--all-features --doc" in arch, "archive: the doctests (not in an archive) run here")

    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
    jobs = ci["jobs"]
    shard = jobs.get("test-shard", {})
    matrix = shard.get("strategy", {}).get("matrix", {}).get("shard", [])
    runs = [st.get("run", "") for st in shard.get("steps", [])]
    calls = [r for r in runs if NEXTEST in r and " run " in f" {r} "]
    n = len(matrix)
    expect(n >= 2 and matrix == list(range(1, n + 1)), f"ci.yml test-shard: shards 1..N ({matrix})")
    expect(len(calls) == 1 and calls[0].rstrip().endswith(f'"$SHARD" {n}'),
           f"ci.yml test-shard: runs shard $SHARD of exactly {n}, the matrix size ({calls})")
    expect(sorted(shard.get("needs") or []) == ["test", "test-archive-all"] and "inputs.merge_sha" in str(shard.get("if"))
           and "needs.test.outputs.rust == 'true'" in str(shard.get("if")),
           "ci.yml test-shard: after `test` and `test-archive-all`, on the queue's merge run, unless the change is docs only")
    expect(shard.get("strategy", {}).get("fail-fast") is False and "postgres" in shard.get("services", {})
           and shard.get("env", {}).get("KERNEL_REQUIRE_DB") == "1",
           "ci.yml test-shard: every shard runs (no fail-fast), each with its own database")
    test_run = next((st.get("run", "") for st in jobs["test"]["steps"] if "cargo test" in st.get("run", "")), "")
    expect(f"{NEXTEST} archive" in test_run and f"{NEXTEST} install" in test_run,
           "ci.yml test: the merge run builds the archives (once) instead of running the tests")
    arch_all = jobs.get("test-archive-all", {})
    up = [st["with"]["name"] for job in (jobs["test"], arch_all) for st in job.get("steps", [])
          if str(st.get("uses", "")).startswith("actions/upload-artifact")]
    down = [st for st in shard.get("steps", []) if str(st.get("uses", "")).startswith("actions/download-artifact")]
    names = ["nextest-${{ inputs.merge_sha || github.run_id }}", "nextest-all-${{ inputs.merge_sha || github.run_id }}"]
    expect(up == names and [st["with"]["name"] for st in down] == names
           and len({st["with"]["path"] for st in down}) == 1,
           f"ci.yml: the shards download both archives this merge run uploaded, into one directory ({up})")
    # The two builds side by side (kgap-archive-split-1): `test` the default one, `test-archive-all` the other.
    expect(f'{NEXTEST} archive "$RUNNER_TEMP/nextest" default' in test_run
           and f'{NEXTEST} archive "$RUNNER_TEMP/nextest" all' in all_run,
           "ci.yml: `test` builds the default archive and `test-archive-all` the --all-features one, side by side")
    expect(arch_all.get("if") == "${{ inputs.merge_sha || github.event_name == 'merge_group' }}" and "needs" not in arch_all
           and "postgres" in arch_all.get("services", {})
           and not any(st.get("with", {}).get("mode") == "save" for st in arch_all.get("steps", [])),
           "ci.yml test-archive-all: on every merge run, from the start, with a database; it does not save the cache")
    # test-regen (orch #196, 1 Jan): on the queue's merge run, the generated-files check and the cache save leave
    # `test` (whose end the shards wait for) for a job of their own; a pull request keeps both in `test`.
    merge = "(inputs.merge_sha || github.event_name == 'merge_group')"
    regen = jobs.get("test-regen", {})
    rsteps = regen.get("steps", [])
    rcheck = [st for st in rsteps if st.get("run") == "tools/regen.sh --check"]
    rsave = [st for st in rsteps if "rust-cache" in str(st.get("uses", "")) and st.get("with", {}).get("mode") == "save"]
    expect(regen.get("if") == "${{ inputs.merge_sha || github.event_name == 'merge_group' }}" and "needs" not in regen
           and len(rcheck) == 1 and rcheck[0].get("if") == GATE and len(rsave) == 1 and rsave[0].get("if") == GATE
           and "postgres" in regen.get("services", {}),
           "ci.yml test-regen: on every merge run, from the start, checks the generated files and saves the cache")
    tcheck = [st for st in jobs["test"]["steps"] if "tools/regen.sh --check" in st.get("run", "")]
    tsave = [st for st in jobs["test"]["steps"] if "rust-cache" in str(st.get("uses", ""))
             and "save" in str(st.get("with", {}).get("mode", ""))]
    expect(len(tcheck) == 1 and f"if [ \"$MERGE_RUN\" != true ]; then tools/regen.sh --check;" in tcheck[0]["run"]
           and tcheck[0].get("env", {}).get("MERGE_RUN") == "${{ " + merge + " && 'true' || 'false' }}"
           and len(tsave) == 1 and tsave[0]["with"]["mode"] == "${{ " + merge + " && 'none' || 'save' }}",
           "ci.yml test: a pull request checks the generated files and saves the cache; the merge run leaves both to "
           "test-regen")
    action = yaml.safe_load((ROOT / ".github/actions/rust-cache/action.yml").read_text())
    conds = [str(st.get("if", "")) for st in action["runs"]["steps"]]
    expect(all("inputs.mode == 'restore'" in c or "inputs.mode == 'save'" in c for c in conds),
           "rust-cache: every step runs for mode restore or save only, so mode none runs nothing")


# The UI security suite on pull requests (x-pr-security-in-queue, tools/ci/s4_security.py): skipped on a pull request
# that changes none of its inputs, and what must stay true, each with a planted break that this case catches:
# (1) every merge-queue run (inputs.merge_sha) and every merge_group event runs all shards; (2) a push to main runs
# them; (3) the queue reads a skipped or cancelled suite as not a pass (`security-verdict`); (4) an unreadable diff
# runs them. INPUTS also holds the suite's whole relative-import closure.
def security_runs(wf: dict, event: str, gate: str, merge_sha: str = "") -> bool:
    """Whether s4-checks.yml starts `security` once `tenants` passed with output security=<gate>."""
    cond = wf["jobs"]["security"].get("if", True)
    cond = cond if not isinstance(cond, str) or "${{" in cond else "${{ " + cond + " }}"
    ctx = {"github": {"event_name": event, "ref": "refs/heads/main", "sha": "s", "event": {}},
           "inputs": {"merge_sha": merge_sha} if merge_sha else {},
           "needs": {"tenants": {"result": "success", "outputs": {"security": gate}}}}
    return concurrency._truthy(concurrency.evaluate(cond, ctx))


def security_run_problems(wf: dict) -> list[str]:
    bad = []
    for what, event, sha in [("a merge-queue run", "push", "m"), ("a merge-queue run from a pull request event",
                             "pull_request", "m"), ("a merge_group event", "merge_group", ""),
                             ("a push to main", "push", ""), ("a dispatch", "workflow_dispatch", "")]:
        if not security_runs(wf, event, "false", sha):
            bad.append(f"{what} skips the security shards when the gate says false")
    if not security_runs(wf, "pull_request", "true"):
        bad.append("a pull request that changes the suite skips it")
    if not security_runs(wf, "pull_request", ""):
        bad.append("a pull request with no gate answer skips the suite")
    return bad


def verdict_problems(fn) -> list[str]:
    bad = []
    for ev, sha, gate, res, want in [
            ("pull_request", "", "false", "skipped", True), ("pull_request", "", "true", "success", True),
            ("push", "m", "true", "success", True), ("push", "", "true", "success", True),
            ("pull_request", "", "true", "skipped", False), ("pull_request", "", "", "skipped", False),
            ("pull_request", "m", "false", "skipped", False), ("push", "m", "true", "skipped", False),
            ("push", "m", "true", "cancelled", False), ("merge_group", "", "false", "skipped", False),
            ("push", "", "false", "skipped", False), ("pull_request", "", "false", "cancelled", False),
            ("pull_request", "", "false", "failure", False), ("push", "m", "true", "", False)]:
        if fn(ev, sha, gate, res)[0] != want:
            bad.append(f"{ev}{' (queue)' if sha else ''} gate={gate or '-'} security={res or '-'} "
                       f"{'refused' if want else 'read as a pass'}")
    return bad


def s4_security_case(d: Path) -> None:
    print("s4 security")
    wf = yaml.safe_load((ROOT / ".github/workflows/s4-checks.yml").read_text())
    # the gate itself, on file lists
    expect(not s4_security.needed(["spikes/s4-ui/src/compiler/x.ts", "packs/core/a.yaml"], "pull_request"),
           "a pull request that changes what the suite tests, not the suite, skips it")
    for pat in s4_security.INPUTS:
        f = pat.replace("*", "action.yml")
        expect(s4_security.needed(["spikes/s4-ui/src/x.ts", f], "pull_request"), f"a pull request changing {f} runs it")
    for ev in ("push", "merge_queue", "merge_group", "workflow_dispatch", "schedule", ""):
        expect(s4_security.needed(["spikes/s4-ui/src/x.ts"], ev), f"event {ev or '(none)'} runs it, whatever the diff")
    expect(s4_security.needed(None, "pull_request") and s4_security.needed([], "pull_request"),
           "(4) a pull request with no known diff, or an empty one, runs it")
    # the gate through changes.py on real merges
    repo, main = merge_with(d, "s4sec", {"spikes/s4-ui/src/compiler/x.ts": "x\n"})
    expect(run(repo, "pull_request")["s4_security"] == "false", "changes.py: a pull request off the suite gives false")
    expect(run(repo, "push", main)["s4_security"] == "true", "(1) changes.py: the queue's merge (--base) gives true")
    expect(run(repo, "push")["s4_security"] == "true", "(2) changes.py: a push gives true")
    sh(repo, "git", "checkout", "-q", "HEAD^2")
    expect(run(repo, "pull_request")["s4_security"] == "true", "(4) changes.py: a diff it cannot read gives true")
    repo, _ = merge_with(d, "s4sec-suite", {s4_security.SUITE: "t\n"})
    expect(run(repo, "pull_request")["s4_security"] == "true", "changes.py: a pull request changing the suite gives true")
    # the workflow: who starts `security`
    r = security_run_problems(wf)
    expect(not r, f"(1)(2) the queue, merge_group, main and a changed suite run every shard ({r})")
    expect(not security_runs(wf, "pull_request", "false"), "a pull request the gate clears skips the shards")
    for plant, cond in [("the gate alone", "${{ needs.tenants.outputs.security != 'false' }}"),
                        ("no merge_sha term", "${{ github.event_name != 'pull_request' || needs.tenants.outputs.security != 'false' }}")]:
        w = copy.deepcopy(wf)
        w["jobs"]["security"]["if"] = cond
        expect(security_run_problems(w), f"planted: a `security` condition with {plant} is caught")
    t = wf["jobs"]["tenants"]
    gate = [st for st in t["steps"] if st.get("id") == "changes"]
    expect(len(gate) == 1 and "tools/ci/changes.py ${BASE:+--base \"$BASE\"}" in gate[0]["run"]
           and gate[0].get("env", {}).get("BASE") == "${{ inputs.base || github.event.merge_group.base_sha }}"
           and t["outputs"].get("security") == "${{ steps.changes.outputs.s4_security }}",
           "`tenants` runs changes.py with the queue's base and gives its s4_security as output `security`")
    depth = t["steps"][0]["with"]["fetch-depth"]
    pr = {"github": {"event_name": "pull_request"}, "inputs": {}}
    expect(concurrency.evaluate(depth, pr) == "2", f"a pull request's checkout has the merge ref's parents ({depth})")
    # (3) the verdict
    expect(not verdict_problems(s4_security.verdict), f"(3) only a pass, or the gate's skip on a pull request, counts "
           f"({verdict_problems(s4_security.verdict)})")
    expect(verdict_problems(lambda ev, sha, gate, res: (res in ("success", "skipped"), "")),
           "planted: a verdict that reads a skipped suite as a pass is caught")
    v = wf["jobs"].get("security-verdict", {})
    env = next((st.get("env", {}) for st in v.get("steps", []) if "s4_security.py verdict" in st.get("run", "")), {})
    expect(set(v.get("needs", [])) == {"tenants", "security"} and "always()" in str(v.get("if", ""))
           and env == {"EVENT": "${{ github.event_name }}", "MERGE_SHA": "${{ inputs.merge_sha }}",
                       "GATE": "${{ needs.tenants.outputs.security }}", "RESULT": "${{ needs.security.result }}"},
           "(3) `security-verdict` always runs after `security` and reads its result, the gate, the event and merge_sha")
    for res, code in (("success", 0), ("cancelled", 1), ("skipped", 1)):
        p = subprocess.run([sys.executable, str(HERE / "s4_security.py"), "verdict"], capture_output=True, text=True,
                           env={**os.environ, "EVENT": "push", "MERGE_SHA": "m", "GATE": "true", "RESULT": res})
        expect(p.returncode == code, f"(3) the verdict script exits {code} for a queue run whose suite is {res}")
    # INPUTS holds the suite's harness
    missing = sorted(set(s4_security.harness_files(ROOT)) - set(s4_security.INPUTS))
    expect(not missing, f"INPUTS holds the suite and its whole relative-import closure ({missing} missing)")
    fake = d / "s4sec-harness"
    (fake / Path(s4_security.SUITE).parent).mkdir(parents=True)
    (fake / s4_security.SUITE).write_text("import { a } from './helpers.ts';\nimport { b } from '../extra.ts';\n")
    (fake / Path(s4_security.SUITE).parent / "helpers.ts").write_text("export const a = 1;\n")
    (fake / Path(s4_security.SUITE).parent.parent / "extra.ts").write_text("export const b = 1;\n")
    got = sorted(set(s4_security.harness_files(fake)) - set(s4_security.INPUTS))
    expect(got == ["spikes/s4-ui/test/extra.ts"], f"planted: a new import of the suite outside INPUTS is caught ({got})")


def main() -> int:
    with tempfile.TemporaryDirectory() as d:
        planted(Path(d))
        prune_case(Path(d))
        registry_case(Path(d))
        skills_selftest(Path(d))
        crate_scope_case(Path(d))
        speed_case(Path(d))
        nextest_case(Path(d))
        s4_security_case(Path(d))
    wiring()
    speed_wiring()
    routing()
    script_paths()
    concurrency_case()
    main_push_case()
    queued_script_case()
    print(f"\nci gate self-test: {len(FAILS)} failure(s)")
    return 1 if FAILS else 0


if __name__ == "__main__":
    sys.exit(main())
