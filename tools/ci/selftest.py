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
5. Routing: every workflow job can run on the self-hosted runner when repository variable AP_RUNS_ON is set
   (docs/runner.md), or is one of the listed exceptions with its reason; a planted plain `runs-on` job fails it.
   Hosted-only workflows (the 15-minute watchdog) run on `ubuntu-latest` and never on the self-hosted runner.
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
   a contract version.
"""
from __future__ import annotations

import copy
import os
import re
import shutil
import subprocess
import sys
import tempfile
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
    expect(str(rep.get("if")) == "${{ always() }}" and set(rep["needs"]) == {"mutate", "mutate-ap", "tests", "tests-ap", "s8"}
           and "labels=nightly-red" in str(rep["steps"]), "nightly.yml: any red opens or updates the nightly-red issue")
    runs = " ".join(str(st.get("run", "")) for st in rep["steps"])
    expect(not re.search(r"(^|[\s;|(])gh\s", runs) and "curl" in runs and rep["permissions"].get("issues") == "write",
           "nightly.yml report: the issue goes through the REST API with the job token, not the gh CLI")
    shards = [jobs[j].get("strategy", {}).get("matrix", {}).get("shard") for j in ("mutate", "mutate-ap")]
    pick = next(st for st in jobs["mutate"]["steps"] if st.get("id") == "pick")
    expect(shards == [[0, 1, 2, 3]] * 2 and "% 4 == k" in pick["run"] and "--only" in pick["run"],
           "nightly.yml mutate: 4 shards, each taking every 4th CI entry")
    others = [f.name for f in (ROOT / ".github/workflows").glob("*.yml")
              if "scripts/mutate.sh --ci" in f.read_text() and f.name != "nightly.yml"]
    expect(not others, f"no pull-request workflow runs the mutation catalogue ({others})")

SPEED = "tools/ci/runner-speed.sh"
SPEED_IF = "runner.environment == 'self-hosted'"
# Workflow file -> jobs whose steps must run the speed step (the self-hosted twin shares them by YAML anchor).
SPEED_JOBS = {"ci.yml": ("check", "check-ap", "test", "test-ap"), "nightly.yml": ("mutate", "mutate-ap"),
              "s8-metrics.yml": ("test", "test-ap")}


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

# runs-on of a plain job: the self-hosted runner when AP_RUNS_ON is set, else the hosted label.
ROUTED = re.compile(r"^\$\{\{ vars\.AP_RUNS_ON && fromJSON\(vars\.AP_RUNS_ON\) \|\| '[a-z0-9.-]+' \}\}$")
TWIN_HOSTED_IF, TWIN_AP_IF, TWIN_AP_RUNS_ON = "${{ !vars.AP_RUNS_ON }}", "${{ vars.AP_RUNS_ON }}", "${{ fromJSON(vars.AP_RUNS_ON) }}"
# ci.yml's check: the `select` job picks the hosted `check` or its `[self-hosted, ap]` twin (AP_RUNS_ON forces the twin).
SELECT_PAIR = {"check": "needs.select.outputs.self != 'true'", "check-ap": "needs.select.outputs.self == 'true'",
               "test": "needs.select.outputs.self != 'true'", "test-ap": "needs.select.outputs.self == 'true'"}
# Jobs that stay GitHub-hosted on purpose, each with its reason (docs/runner.md, "Every job on the runner").
ROUTING_EXCEPTIONS = {
    ("merge-queue.yml", r"select"): "generated merge queue, not moved (docs/runner.md); its checks are the routed workflows",
    ("merge-queue-approval.yml", r"(prepare|land)-\d+"): "generated merge queue, not moved (docs/runner.md); land pushes to main with a write token",
    ("deploy.yml", r"build"): "docker build and push need a container engine, which the runner does not have",
    ("deploy.yml", r"dev|staging|prod"): "manual deployment holding environment secrets: stays GitHub-hosted until the owner decides",
    ("demo-binary.yml", r"bundle"): "manual demo-laptop build for aarch64-apple-darwin: needs a macOS runner, the self-hosted one is Linux",
}
# Workflows whose every job runs GitHub-hosted, never on the self-hosted runner: `runs-on: ubuntu-latest`, no job
# `if`, and AP_RUNS_ON nowhere in the job (not in runs-on, env, steps or their ifs), so setting AP_RUNS_ON never moves
# or skips them.
HOSTED_ONLY = {
    "watchdog.yml": "scheduled every 15 minutes: the repository is public, so hosted minutes are free, and a "
                    "self-hosted runner must never be attached to a public repository",
}
HOSTED_LABEL = "ubuntu-latest"


def self_hosted_only(job: dict) -> bool:
    """The gated form: runs only while AP_RUNS_ON is set, and then only on the runner it names."""
    return str(job.get("if")) == TWIN_AP_IF and job.get("runs-on") == TWIN_AP_RUNS_ON


def hosted_only(job: dict) -> bool:
    """Always GitHub-hosted: the plain hosted label, no job `if`, and nothing anywhere in the job reads AP_RUNS_ON."""
    return job.get("runs-on") == HOSTED_LABEL and "if" not in job and "AP_RUNS_ON" not in str(job)


def routing_problems(workflows: dict[str, dict]) -> list[str]:
    """Jobs that cannot run on the self-hosted runner when AP_RUNS_ON is set and are not a listed exception."""
    bad = []
    for wf, doc in sorted(workflows.items()):
        jobs = doc.get("jobs") or {}
        for name, job in jobs.items():
            where = f"{wf} {name}"
            if "uses" in job and "runs-on" not in job:
                continue  # a reusable workflow call: the called workflow's own jobs are checked
            runs_on = job.get("runs-on")
            if wf in HOSTED_ONLY:
                if not hosted_only(job):
                    bad.append(f"{where}: runs-on {runs_on!r} could run self-hosted or be skipped (hosted only: "
                               f"runs-on {HOSTED_LABEL}, no job if, AP_RUNS_ON nowhere in the job)")
                continue
            if isinstance(runs_on, str) and ROUTED.match(runs_on):
                continue
            if any(f == wf and re.fullmatch(pat, name) for f, pat in ROUTING_EXCEPTIONS):
                continue
            if wf == "ci.yml" and name in SELECT_PAIR:
                base = name.removesuffix("-ap")
                twin = jobs.get(base if name.endswith("-ap") else f"{base}-ap")
                ok = (str(job.get("if")) == SELECT_PAIR[name] and twin is not None
                      and twin.get("steps") == job.get("steps")
                      and (runs_on == ["self-hosted", "ap"] and job.get("name") == base if name.endswith("-ap")
                           else twin.get("name") == base))
                if not ok:
                    bad.append(f"{where}: not the select pair ({base} / [self-hosted, ap] {base}-ap, same steps)")
                continue
            if name.endswith("-ap") and name[:-3] in jobs:
                hosted = jobs[name[:-3]]
                ok = (str(job.get("if")) == TWIN_AP_IF and runs_on == TWIN_AP_RUNS_ON
                      and job.get("name") == name[:-3] and job.get("steps") == hosted.get("steps")
                      and str(hosted.get("if")) == TWIN_HOSTED_IF and "services" in hosted)
                if not ok:
                    bad.append(f"{where}: not a twin of `{name[:-3]}` (if AP_RUNS_ON, fromJSON runs-on, same name and steps)")
                continue
            if f"{name}-ap" in jobs and "services" in job and str(job.get("if")) == TWIN_HOSTED_IF:
                continue  # the hosted half of a twin pair; the -ap half is checked above
            if self_hosted_only(job):
                continue  # skipped unless AP_RUNS_ON is set, then on the runner it names: never hosted
            bad.append(f"{where}: runs-on {runs_on!r} ignores AP_RUNS_ON (use the routed runs-on, a services twin pair, "
                       "or list it in ROUTING_EXCEPTIONS with a reason)")
    return bad


def routing() -> None:
    print("routing (AP_RUNS_ON)")
    workflows = {p.name: yaml.safe_load(p.read_text()) for p in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    bad = routing_problems(workflows)
    expect(not bad, f"every workflow job runs on the self-hosted runner under AP_RUNS_ON or is a listed exception {bad}")
    used = [(f, pat) for f, pat in ROUTING_EXCEPTIONS
            if any(re.fullmatch(pat, j) for j in (workflows.get(f, {}).get("jobs") or {}))]
    expect(len(used) == len(ROUTING_EXCEPTIONS), f"every routing exception still names a job ({used})")
    for wf in HOSTED_ONLY:
        expect(bool((workflows.get(wf) or {}).get("jobs")), f"hosted-only {wf} still exists with jobs")

    def planted(change) -> list[str]:
        w = copy.deepcopy(workflows)
        change(w)
        return routing_problems(w)
    r = planted(lambda w: w["leaks.yml"]["jobs"].__setitem__("planted", {"runs-on": "ubuntu-latest", "steps": []}))
    expect(r == ["leaks.yml planted: runs-on 'ubuntu-latest' ignores AP_RUNS_ON (use the routed runs-on, a services "
                 "twin pair, or list it in ROUTING_EXCEPTIONS with a reason)"], f"planted plain runs-on job fails ({r})")
    r = planted(lambda w: w["leaks.yml"]["jobs"]["check"].__setitem__("runs-on", "ubuntu-latest"))
    expect(len(r) == 1 and "leaks.yml check" in r[0], f"a routed job turned plain fails ({r})")
    r = planted(lambda w: w["nightly.yml"]["jobs"].pop("mutate-ap"))
    expect(len(r) == 1 and "nightly.yml mutate" in r[0], f"a services job without its -ap twin fails ({r})")
    r = planted(lambda w: w["s8-metrics.yml"]["jobs"]["test-ap"].__setitem__("if", "${{ false }}"))
    expect(len(r) == 1 and "s8-metrics.yml test-ap" in r[0], f"a twin that never runs fails ({r})")
    r = planted(lambda w: w["s8-metrics.yml"]["jobs"]["test-ap"].__setitem__("steps", []))
    expect(len(r) == 1 and "s8-metrics.yml test-ap" in r[0], f"a twin with other steps fails ({r})")
    r = planted(lambda w: w["ci.yml"]["jobs"].pop("test-ap"))
    expect(len(r) == 1 and "ci.yml test" in r[0], f"the test job without its self-hosted twin fails ({r})")
    r = planted(lambda w: w["ci.yml"]["jobs"]["check-ap"].__setitem__("runs-on", "ubuntu-latest"))
    expect(len(r) == 1 and "ci.yml check-ap" in r[0], f"check-ap off the self-hosted runner fails ({r})")
    r = planted(lambda w: w["merge-queue-approval.yml"]["jobs"].__setitem__("planted-1", {"runs-on": "ubuntu-latest", "steps": []}))
    expect(len(r) == 1 and "merge-queue-approval.yml planted-1" in r[0], f"an exception covers its named jobs only ({r})")
    r = planted(lambda w: w["leaks.yml"]["jobs"]["check"].update({"if": TWIN_AP_IF, "runs-on": TWIN_AP_RUNS_ON}))
    expect(r == [], f"a job gated on AP_RUNS_ON with the fromJSON runs-on is routed ({r})")
    for wf in HOSTED_ONLY:
        job = next(iter(workflows[wf]["jobs"]))
        r = planted(lambda w: w[wf]["jobs"][job].__setitem__(
            "runs-on", "${{ vars.AP_RUNS_ON && fromJSON(vars.AP_RUNS_ON) || 'ubuntu-latest' }}"))
        expect(len(r) == 1 and f"{wf} {job}" in r[0], f"{wf}: the routed runs-on (self-hosted under AP_RUNS_ON) fails ({r})")
        r = planted(lambda w: w[wf]["jobs"][job].update({"if": TWIN_AP_IF, "runs-on": TWIN_AP_RUNS_ON}))
        expect(len(r) == 1 and f"{wf} {job}" in r[0], f"{wf}: the self-hosted-only gated form fails ({r})")
        r = planted(lambda w: w[wf]["jobs"][job].__setitem__("if", TWIN_HOSTED_IF))
        expect(len(r) == 1 and f"{wf} {job}" in r[0], f"{wf}: an AP_RUNS_ON gate that skips the hosted job fails ({r})")
        r = planted(lambda w: w[wf]["jobs"][job].__setitem__("runs-on", ["self-hosted", "ap"]))
        expect(len(r) == 1 and f"{wf} {job}" in r[0], f"{wf}: a self-hosted label fails ({r})")
        r = planted(lambda w: w[wf]["jobs"][job].__setitem__("if", "${{ github.event_name == 'schedule' }}"))
        expect(len(r) == 1 and f"{wf} {job}" in r[0], f"{wf}: any job if (it could skip the job) fails ({r})")
        r = planted(lambda w: w[wf]["jobs"][job]["steps"].append({"if": TWIN_AP_IF, "run": "true"}))
        expect(len(r) == 1 and f"{wf} {job}" in r[0], f"{wf}: AP_RUNS_ON in a step fails ({r})")
        r = planted(lambda w: w[wf]["jobs"][job].__setitem__("env", {"RUNNER": "${{ vars.AP_RUNS_ON }}"}))
        expect(len(r) == 1 and f"{wf} {job}" in r[0], f"{wf}: AP_RUNS_ON in the job env fails ({r})")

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
    # test and test-ap share one step list (YAML anchor), so the planted step shows in both.
    expect(len(r) == 2 and all("s8-metrics.yml test" in x for x in r), f"a root-relative script in a spike-directory job fails ({r})")
    r = planted("ci.yml", "check", {"name": "p", "working-directory": "spikes/x", "run": "scripts/mutate.sh --check"})
    expect(len(r) == 2 and all("ci.yml check" in x for x in r), f"a step-level working directory counts too ({r})")
    r = planted("s8-metrics.yml", "test", {"name": "p", "run": '"$GITHUB_WORKSPACE/' + SPEED + '"'})
    expect(r == [], f"$GITHUB_WORKSPACE/... is accepted in a spike-directory job ({r})")
    r = planted("s8-metrics.yml", "test", {"name": "p", "working-directory": ".", "run": SPEED})
    expect(r == [], f"working-directory: . is accepted ({r})")


def prune_case(d: Path) -> None:
    print("cache prune")
    t = d / "target"
    keep = ["debug/deps/libserde-0123456789abcdef.rlib", "debug/deps/libkernel_extra-0123456789abcdef.rlib",
            "debug/.fingerprint/serde-0123456789abcdef/x", "debug/build/ring-0123456789abcdef/out"]
    drop = ["debug/deps/libkernel-0123456789abcdef.rlib", "debug/deps/kernel_api-0123456789abcdef",
            "debug/deps/server-fedcba9876543210.d", "debug/.fingerprint/kernel-api-0123456789abcdef/x",
            "debug/build/kernel-0123456789abcdef/out", "debug/incremental/k/x", "debug/server"]
    for rel in keep + drop:
        (t / rel).parent.mkdir(parents=True, exist_ok=True)
        (t / rel).write_text("x")
    prune.prune(t, {"kernel", "kernel-api", "kernel_api", "server"})
    expect(all((t / k).exists() for k in keep), "prune keeps dependency builds (also one named like a member)")
    left = [r for r in drop if (t / r).exists()]
    expect(not left, f"prune drops the workspace's own artifacts ({left})")


def concurrency_case() -> None:
    print("concurrency")
    ev = concurrency.evaluate
    ctx = {"github": {"event_name": "push", "ref": "refs/heads/main", "sha": "s"}, "inputs": {}}
    expect(ev("${{ !inputs.merge_sha }}", ctx) is True and ev("${{ inputs.merge_sha && 'x' || 'y' }}", ctx) == "y"
           and ev("a-${{ format('{0}-{1}', github.ref, github.sha) }}", ctx) == "a-refs/heads/main-s"
           and ev("${{ github.event_name == 'PUSH' }}", ctx) is True and ev(False, ctx) is False,
           "the expression interpreter: !, && / || values, format(), case-insensitive ==, plain scalars")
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
    r = planted("s4-checks.yml", lambda c: c.__setitem__("group", c["group"].replace("format('mq-{0}', inputs.merge_sha)", "'mq'")))
    expect(r == ["s4-checks.yml: merge-queue runs are not one group per merge commit ('s4-checks-mq', 's4-checks-mq')"],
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


def main() -> int:
    with tempfile.TemporaryDirectory() as d:
        planted(Path(d))
        prune_case(Path(d))
        registry_case(Path(d))
        speed_case(Path(d))
    wiring()
    speed_wiring()
    routing()
    script_paths()
    concurrency_case()
    print(f"\nci gate self-test: {len(FAILS)} failure(s)")
    return 1 if FAILS else 0


if __name__ == "__main__":
    sys.exit(main())
