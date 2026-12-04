#!/usr/bin/env python3
"""Self-test of tools/regen.sh (seconds, no cargo, no network; a step of ci.yml).

1. Planted generators in a temporary tree: a fresh tree passes --check; a hand-edited output fails it by name with a
   diff stat and is left exactly as it was (--check is read-only); a new file in an output glob fails it and is
   removed again; write mode fixes the tree; a failing generator exits 2; a read-only `check` command is used when
   given; `run_if` skips a generator in write mode.
   A generator must prove it ran: a no-op `cargo test` (0 tests matched) and a no-op command that leaves a declared
   output unwritten fail with exit 2; a command that cannot start exits 2 (not 1, "stale"); a run interrupted mid-check
   leaves the tree as it was; an authoritative generator's orphan output is stale; regen.sh stops with the fix when no
   Python >= 3.11 is on PATH.
2. The real inventory (tools/regen/generated.toml): every output glob matches a tracked file; every tracked data file
   that says it is generated is owned by a generator; the files that must conflict loudly (hand-written migrations,
   routes, the allow list, Cedar policies) are owned by none and have no `.gitattributes` merge driver.
"""
from __future__ import annotations

import fnmatch
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
import regen  # noqa: E402

FAILS: list[str] = []


def expect(ok: bool, what: str) -> None:
    print(("  ok    " if ok else "  FAIL  ") + what)
    if not ok:
        FAILS.append(what)


def call(root: Path, cfg: Path, *args: str) -> tuple[int, str]:
    p = subprocess.run([sys.executable, str(HERE / "regen.py"), "--root", str(root), "--config", str(cfg), *args],
                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return p.returncode, p.stdout


PY = sys.executable
PLANTED = f"""
[[generator]]
name = "upper"
run = ["{PY}", "-c", "import pathlib; pathlib.Path('out/upper.txt').write_text(pathlib.Path('src.txt').read_text().upper())"]
outputs = ["out/upper.txt"]
after_merge = "regenerate"
scope = "root"

[[generator]]
name = "split"
run = ["{PY}", "-c", "import pathlib\\nfor w in pathlib.Path('src.txt').read_text().split(): pathlib.Path('out/w-' + w + '.txt').write_text(w + '\\\\n')"]
outputs = ["out/w-*.txt"]
after_merge = "regenerate"
scope = "root"

[[generator]]
name = "checked"
run = ["{PY}", "-c", "raise SystemExit('run must not be called by --check')"]
check = ["{PY}", "-c", "import pathlib, sys; sys.exit(pathlib.Path('flag').exists())"]
outputs = ["out/upper.txt"]
after_merge = "redo"
scope = "root"
run_if = ["{PY}", "-c", "raise SystemExit(1)"]

[[generator]]
name = "spike"
run = ["{PY}", "-c", "raise SystemExit(3)"]
outputs = ["out/upper.txt"]
after_merge = "regenerate"
scope = "spike"
"""


def planted() -> None:
    with tempfile.TemporaryDirectory() as d:
        t = Path(d)
        cfg = t / "generated.toml"
        cfg.write_text(PLANTED)
        (t / "out").mkdir()
        (t / "src.txt").write_text("alpha beta\n")
        code, out = call(t, cfg)
        expect(code == 0 and "checked: skipped" in out, f"write mode writes the tree; run_if skips (exit {code})")
        code, out = call(t, cfg, "--check")
        expect(code == 0, f"a fresh tree passes --check, spikes not run ({code}: {out.strip()[-120:]})")

        (t / "out/upper.txt").write_text("ALPHA BETA\nhand edit\n")
        code, out = call(t, cfg, "--check")
        expect(code == 1 and "out/upper.txt | +0 -1 lines" in out,
               f"a hand-edited output fails --check by name with a diff stat ({code}: {out!r})")
        expect((t / "out/upper.txt").read_text() == "ALPHA BETA\nhand edit\n",
               "--check leaves the hand-edited file as it was")

        (t / "src.txt").write_text("alpha beta gamma\n")
        (t / "out/upper.txt").write_text("ALPHA BETA GAMMA\n")
        code, out = call(t, cfg, "--check")
        expect(code == 1 and "out/w-gamma.txt | new file" in out and not (t / "out/w-gamma.txt").exists(),
               f"a file the generator would add fails --check and is removed again ({code})")
        code, _ = call(t, cfg)
        code2, _ = call(t, cfg, "--check")
        expect(code == 0 and code2 == 0 and (t / "out/w-gamma.txt").exists(), "write mode fixes the tree")

        (t / "flag").write_text("")
        code, out = call(t, cfg, "--check")
        expect(code == 1 and "checked: STALE" in out and "must not be called" not in out,
               f"--check runs `check`, never `run`, where a generator has one ({code})")
        (t / "flag").unlink()

        code, out = call(t, cfg, "--check", "--spikes")
        expect(code == 2 and "spike: FAILED" in out, f"a failing generator exits 2 ({code})")
        code, out = call(t, cfg, "--only", "nope")
        expect(code == 2, "an unknown --only name is refused")
        cfg.write_text(PLANTED.replace('scope = "spike"', 'scope = "spike"\nwhatever = 1'))
        code, out = call(t, cfg, "--check")
        expect(code != 0 and "unknown ['whatever']" in out, "an unknown key in generated.toml is refused")


def gen(name: str, run: list[str], outputs: list[str], extra: str = "") -> str:
    q = ", ".join(json.dumps(x) for x in run)  # a TOML basic string takes JSON's escapes
    o = ", ".join(json.dumps(x) for x in outputs)
    return (f'[[generator]]\nname = "{name}"\nrun = [{q}]\noutputs = [{o}]\nafter_merge = "regenerate"\n'
            f'scope = "root"\n{extra}\n')


def tree(d: str, cfg: str) -> tuple[Path, Path]:
    t = Path(d)
    (t / "generated.toml").write_text(cfg)
    (t / "out").mkdir()
    (t / "out/a.txt").write_text("committed\n")
    return t, t / "generated.toml"


def fake_cargo(t: Path, passed: int) -> str:
    """A `cargo` that prints what `cargo test -q <filter>` prints, writes out/a.txt only when a test ran."""
    (t / "bin").mkdir(exist_ok=True)
    f = t / "bin/cargo"
    f.write_text(f"#!{PY}\nimport pathlib\nprint('running {passed} tests')\n"
                 f"print('test result: ok. {passed} passed; 0 failed; 0 ignored; 0 measured; 7 filtered out')\n"
                 + ("pathlib.Path('out/a.txt').write_text('committed\\n')\n" if passed else ""))
    f.chmod(0o755)
    return str(f)


def proofs() -> None:
    # F1: a generator that runs but writes nothing must not pass as fresh.
    with tempfile.TemporaryDirectory() as d:
        t, cfg = tree(d, "")
        cfg.write_text(gen("renamed", [fake_cargo(t, 0), "test", "-q", "gone_test"], ["out/a.txt"]))
        code, out = call(t, cfg, "--check")
        expect(code == 2 and "renamed: FAILED" in out and "ran no test" in out,
               f"a `cargo test` whose filter matches 0 tests fails (exit 2), not fresh ({code}: {out.strip()[-160:]!r})")
        cfg.write_text(gen("one", [fake_cargo(t, 1), "test", "-q", "a_test"], ["out/a.txt"]))
        code, out = call(t, cfg, "--check")
        expect(code == 0, f"a `cargo test` that ran its test passes ({code}: {out.strip()[-160:]!r})")
    with tempfile.TemporaryDirectory() as d:
        t, cfg = tree(d, gen("noop", [PY, "-c", "pass"], ["out/a.txt", "out/never.txt"]))
        code, out = call(t, cfg, "--check")
        expect(code == 2 and "did not write out/never.txt" in out,
               f"a generator that leaves a declared output unwritten fails (exit 2) ({code}: {out.strip()[-160:]!r})")
    # F2: a generator that cannot start is a failed generator; an interrupted --check restores the tree.
    with tempfile.TemporaryDirectory() as d:
        t, cfg = tree(d, gen("absent", ["regen-selftest-no-such-command"], ["out/a.txt"]))
        code, out = call(t, cfg, "--check")
        expect(code == 2 and "absent: FAILED" in out and "Traceback" not in out,
               f"a command not on PATH fails the generator (exit 2), no traceback ({code}: {out.strip()[-160:]!r})")
        expect(sorted(p.name for p in (t / "out").iterdir()) == ["a.txt"]
               and (t / "out/a.txt").read_text() == "committed\n", "... and the tree is unchanged")
    with tempfile.TemporaryDirectory() as d:
        interrupt = ("import os, pathlib, signal, time; pathlib.Path('out/a.txt').write_text('half\\n'); "
                     "pathlib.Path('out/new.txt').write_text('x'); os.kill(os.getppid(), signal.SIGINT); time.sleep(5)")
        t, cfg = tree(d, gen("crash", [PY, "-c", interrupt], ["out/*.txt"]))
        code, out = call(t, cfg, "--check")
        expect(code != 0 and (t / "out/a.txt").read_text() == "committed\n" and not (t / "out/new.txt").exists(),
               f"a --check interrupted mid-run (Ctrl-C) restores the tree ({code}: {out.strip()[-160:]!r})")
    # F3: an authoritative generator's output it no longer writes is an orphan.
    with tempfile.TemporaryDirectory() as d:
        writes_a = [PY, "-c", "import pathlib; pathlib.Path('out/a.txt').write_text('committed\\n')"]
        t, cfg = tree(d, gen("auth", writes_a, ["out/*.txt"], "authoritative = true"))
        (t / "out/orphan.txt").write_text("from a dropped target\n")
        code, out = call(t, cfg, "--check")
        expect(code == 1 and "out/orphan.txt | deleted" in out and (t / "out/orphan.txt").exists()
               and (t / "out/a.txt").read_text() == "committed\n",
               f"an orphan of an authoritative generator fails --check and is left in place ({code}: {out!r})")
        code, _ = call(t, cfg)
        code2, _ = call(t, cfg, "--check")
        expect(code == 0 and code2 == 0 and not (t / "out/orphan.txt").exists(), "write mode removes the orphan")
        cfg.write_text(gen("auth", writes_a, ["out/*.txt"]))
        (t / "out/orphan.txt").write_text("x\n")
        code, _ = call(t, cfg, "--check")
        expect(code == 0, "without authoritative an extra file in the glob is not flagged (append-only outputs)")
    # F5: a run that leaves an output's bytes unchanged leaves its mtime unchanged (cargo rebuilds on mtime).
    old_ns = 946684800 * 10**9
    for extra, mode in (("", "--check"), ("", None), ("authoritative = true", "--check"), ("authoritative = true", None)):
        with tempfile.TemporaryDirectory() as d:
            same = [PY, "-c", "import pathlib; pathlib.Path('out/a.txt').write_text('committed\\n')"]
            t, cfg = tree(d, gen("same", same, ["out/*.txt"], extra))
            os.utime(t / "out/a.txt", ns=(old_ns, old_ns))
            code, out = call(t, cfg, *([mode] if mode else []))
            expect(code == 0 and (t / "out/a.txt").stat().st_mtime_ns == old_ns,
                   f"{mode or 'write mode'}{', authoritative' if extra else ''}: an output rewritten with the same "
                   f"bytes keeps its mtime ({code}: {out.strip()[-120:]!r})")
    with tempfile.TemporaryDirectory() as d:
        t, cfg = tree(d, gen("new", [PY, "-c", "import pathlib; pathlib.Path('out/a.txt').write_text('new\\n')"],
                             ["out/a.txt"]))
        os.utime(t / "out/a.txt", ns=(old_ns, old_ns))
        code, _ = call(t, cfg)
        expect(code == 0 and (t / "out/a.txt").stat().st_mtime_ns > old_ns,
               "write mode: an output whose bytes changed gets a new mtime")
    # F4: regen.sh picks a Python >= 3.11 or stops with the fix.
    with tempfile.TemporaryDirectory() as d:
        b = Path(d)
        old = b / "python3"
        old.write_text("#!/bin/sh\necho \"ModuleNotFoundError: No module named 'tomllib'\" >&2\nexit 1\n")
        old.chmod(0o755)
        bash = shutil.which("bash") or "/bin/bash"
        env = {**os.environ, "PATH": str(b)}
        p = subprocess.run([bash, str(HERE.parent / "regen.sh"), "--list"], env=env, capture_output=True, text=True)
        expect(p.returncode == 2 and "needs Python 3.11 or newer" in p.stderr,
               f"regen.sh with only an old python3 and no uv stops with the fix, exit 2 ({p.returncode}: "
               f"{p.stderr.strip()[-160:]!r})")
        old.unlink()
        old.symlink_to(PY)
        p = subprocess.run([bash, str(HERE.parent / "regen.sh"), "--list"], env=env, capture_output=True, text=True)
        expect(p.returncode == 0 and "manifest-golden" in p.stdout,
               f"regen.sh runs on a python3 that is >= 3.11 ({p.returncode}: {p.stderr.strip()[-160:]!r})")


# Data files that say they are generated in their first lines. Source files (.rs, .py, .sh, .ts under tools/) talk
# about generated files in their comments, so they are not markers.
MARKERS = ("@generated", "GENERATED", "Do not edit", "do not edit")
SOURCE = ("*.rs", "*.py", "*.sh", "*.md", "tools/*", "*/tools/*")
# Must conflict loudly and be resolved by hand (AGENTS.md "Flow").
HAND = ["crates/kernel/migrations/*.sql", "crates/server/routes.yaml", "crates/fitness/allow.yaml", "*.cedar"]
# 0002 was generated before the first deployed database and still says so in its first lines; it is frozen (GO2,
# crates/kernel/generated/migrations.lock) and hand-resolved like every migration, so no generator owns it.
FROZEN_GENERATED = {"crates/kernel/migrations/0002_tenant_tables.sql"}


def owned_by(root: Path, gens: list[dict]) -> dict[str, list[str]]:
    """Path -> generators owning it, with the same glob semantics as regen.py."""
    out: dict[str, list[str]] = {}
    for g in gens:
        for p in regen.outputs(root, g):
            out.setdefault(p, []).append(g["name"])
    return out


def marked_unowned(files: dict[str, str], owners: dict[str, list[str]]) -> list[str]:
    """Data files (path -> first lines) that say they are generated but no generator owns."""
    return [p for p, head in files.items()
            if not any(fnmatch.fnmatchcase(p, s) for s in SOURCE) and any(m in head for m in MARKERS)
            and p not in owners]


def heads(paths: list[str]) -> dict[str, str]:
    out = {}
    for p in paths:
        f = ROOT / p
        if f.is_file():
            with f.open(errors="replace") as fh:
                out[p] = "".join(fh.readline() for _ in range(3))
    return out


def inventory() -> None:
    gens = regen.load(regen.CONFIG)
    tracked = subprocess.run(["git", "ls-files"], cwd=ROOT, capture_output=True, text=True,
                             check=True).stdout.splitlines()
    owners = owned_by(ROOT, gens)
    for g in gens:
        for o in g["outputs"]:
            expect(any(fnmatch.fnmatchcase(p, o) and p in owners for p in tracked),
                   f"{g['name']}: output {o} matches a tracked file")
    unowned = [p for p in marked_unowned(heads(tracked), owners) if p not in FROZEN_GENERATED]
    expect(not unowned, f"every tracked file marked as generated has a generator ({unowned})")
    expect(marked_unowned({"packs/x/generated/new.json": "// GENERATED by a new tool. Do not edit.\n",
                           "tools/x/gen.py": "# writes GENERATED files\n"}, owners) == ["packs/x/generated/new.json"],
           "a planted generated file nobody owns is reported (a source file that mentions it is not)")
    loud = [p for p in tracked if any(fnmatch.fnmatchcase(p, h) for h in HAND)]
    expect(FROZEN_GENERATED <= set(loud), "the frozen 0002 is a hand-resolved migration")
    expect(len(loud) >= 4, f"the hand-resolved files exist ({len(loud)})")
    claimed = [(p, owners[p]) for p in loud if p in owners]
    expect(not claimed, f"no generator owns a hand-written migration, routes, allow list or policy ({claimed})")
    attrs = [ln for p in tracked if p == ".gitattributes" or p.endswith("/.gitattributes")
             for ln in (ROOT / p).read_text().splitlines() if "merge=" in ln]
    expect(not attrs, f"no .gitattributes merge driver: conflicts stay loud ({attrs})")


planted()
proofs()
inventory()
print(f"\nregen self-test: {len(FAILS)} failure(s)")
sys.exit(1 if FAILS else 0)
