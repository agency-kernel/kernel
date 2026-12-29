#!/usr/bin/env python3
"""Self-test of tools/contract/bump.py: the digest matches every row of contracts/frozen.yaml (an independent oracle:
the Rust code wrote them), and finish() turns a blessed v<n+1> into a complete version in a temporary copy."""
from __future__ import annotations

import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bump  # noqa: E402
import mainref  # noqa: E402  (bump put tools/ on the path)

ROOT = bump.ROOT
FAILS: list[str] = []


def expect(ok: bool, what: str) -> None:
    print(("  ok    " if ok else "  FAIL  ") + what)
    if not ok:
        FAILS.append(what)


frozen = (ROOT / "contracts/frozen.yaml").read_text()
rows = re.findall(r'(?m)^  - version: (\d+)\n    files:\n((?:      .*\n)+)', frozen)
for v, files in rows:
    for f, d in re.findall(r'      ([\w.-]+): "([^"]+)"', files):
        expect(bump.digest((ROOT / f"contracts/v{v}/{f}").read_text()) == d, f"digest of v{v}/{f} matches its row")

with tempfile.TemporaryDirectory() as d:
    t = Path(d)
    n = max(bump.versions(frozen))
    (t / "contracts").mkdir()
    (t / "docs").mkdir()
    shutil.copyfile(ROOT / "contracts/frozen.yaml", t / "contracts/frozen.yaml")
    shutil.copytree(ROOT / f"contracts/v{n}", t / f"contracts/v{n}")
    expect(bump.finish(t, n) == [], "nothing blessed: nothing written")
    (t / "contracts/vnext").mkdir()
    (t / "contracts/vnext/http.json").write_text("{\"planted\": true}\n")
    bump.finish(t, n)
    new = t / "contracts/vnext"
    expect(sorted(p.name for p in new.iterdir()) == sorted(bump.FILES), "unchanged files are copied into vnext")
    after = (t / "contracts/frozen.yaml").read_text()
    expect(after == frozen, "no row: the merge queue numbers vnext and adds its row when the branch lands")
    expect(not (t / f"contracts/v{n + 1}").exists(), "a bump never picks a number")
    doc = (t / "docs/contract-vnext.md").read_text()
    expect(doc.startswith("# Contract vnext") and f"## Contract diff: v{n} to vnext" in doc,
           "the document is vnext's and its diff names the version it was computed from")
    expect("`http.json`: +" in doc and '\n+{"planted": true}\n' in doc, "a changed file shows its diff")
    expect("`surface.txt`: unchanged\n" in doc and "`http-modules.json`: unchanged\n" in doc,
           "an unchanged file is one line")
    # A second bump: the author's notes stay (also those written after the section), the diff is the new one, once.
    (t / "docs/contract-vnext.md").write_text(doc.replace("TODO before review.", "My note.", 1) + "\nA late note.\n")
    shutil.copyfile(t / f"contracts/v{n}/http.json", new / "http.json")
    surface = (t / f"contracts/v{n}/surface.txt").read_text()
    (new / "surface.txt").write_text(surface + "Planted: ``` pub struct Planted ;\n")
    bump.finish(t, n)
    doc = (t / "docs/contract-vnext.md").read_text()
    expect("My note." in doc and "A late note." in doc and doc.startswith("# Contract vnext"),
           "a second bump keeps the author's notes")
    expect(doc.count(bump.DIFF_START) == doc.count(bump.DIFF_END) == 1 and "planted" not in doc
           and "`http.json`: unchanged\n" in doc and "`surface.txt`: +1 -0\n" in doc,
           "a second bump replaces the diff section")
    expect("\n````diff\n" in doc and "\n````\n" in doc, "backticks in a contract file cannot close the diff's fence")
    bump.finish(t, n)
    expect((t / "docs/contract-vnext.md").read_text() == doc, "a bump with nothing new leaves the document as it is")
    vnext_wrong = lambda: [w for w in bump.check(t) if "vnext" in w or "not a number" in w]
    expect(vnext_wrong() == [], f"--check: a complete vnext passes ({vnext_wrong()})")
    (t / "contracts/vnext/surface.txt").unlink()
    expect(any("vnext/surface.txt: missing" in w for w in bump.check(t)), "--check: an incomplete vnext fails")
    (t / "docs/contract-vnext.md").unlink()
    expect(any("contract-vnext.md: missing" in w for w in bump.check(t)), "--check: a vnext without its document fails")
    (t / "contracts/frozen.yaml").write_text(frozen + "  - version: next\n")
    expect(any("not a number" in w for w in bump.check(t)), "--check: a vnext row in frozen.yaml fails")

with tempfile.TemporaryDirectory() as d:
    # --redo keeps the branch's notes: its own v3 (from before lane P1) becomes its vnext document.
    t = Path(d)
    (t / "contracts/v3").mkdir(parents=True)
    (t / "docs").mkdir()
    (t / "docs/contract-v3.md").write_text("# Contract v3\n\n## pilot gate 1\n\nRoles added (see contract v2).\n\n"
                                              + bump.diff_section("v2", "v3", *[dict.fromkeys(bump.FILES, x) for x in "ab"]))
    notes = bump.take_notes(t, [3])
    expect(not (t / "contracts/v3").exists() and not (t / "docs/contract-v3.md").exists(),
           "--redo removes the branch's own version")
    for f in bump.FILES:
        (t / "contracts/v3").mkdir(exist_ok=True)
        (t / f"contracts/v3/{f}").write_text(f"main {f}\n")
    (t / "contracts/frozen.yaml").write_text("versions:\n" + "".join(
        f"  - version: {v}\n    files:\n" for v in (1, 2)) + bump.row(3, t))
    (t / "contracts/vnext").mkdir()
    (t / "contracts/vnext/http.json").write_text("branch\n")
    bump.finish(t, 3, notes)
    doc = (t / "docs/contract-vnext.md").read_text()
    expect(bump.without_diff(doc) == "# Contract vnext\n\n## pilot gate 1\n\nRoles added (see contract v2).\n",
           f"a planted note survives --redo as vnext's, only the title renumbered ({doc!r})")
    expect(doc.count(bump.DIFF_START) == 1 and "## Contract diff: v3 to vnext" in doc and "v2 to v3" not in doc
           and "-main http.json" in doc and "+branch" in doc, "--redo replaces the old diff with one from main's version")
    expect(bump.renumber("# Contract v3\nA\n# Contract v5\nB\n", 6) == "# Contract v6\nA\n# Contract v6\nB\n",
           "several notes merge into one document, titles renumbered")
    expect(bump.renumber("# Contract vnext\nsee contract v3\n", 31) == "# Contract v31\nsee contract v3\n",
           "the queue renumbers a vnext title, nothing else")

with tempfile.TemporaryDirectory() as d:
    # --check (what tools/regen.sh --check runs): the tree passes; a hand edit, a lost file and a version without a
    # row each fail, by name.
    t = Path(d)
    shutil.copytree(ROOT / "contracts", t / "contracts")
    # A branch carrying contracts/vnext also carries its notes, which bump.check requires beside it.
    if (ROOT / "docs/contract-vnext.md").exists():
        (t / "docs").mkdir()
        shutil.copy(ROOT / "docs/contract-vnext.md", t / "docs/contract-vnext.md")
    expect(bump.check(t) == [], f"--check: the committed contracts pass ({bump.check(t)})")
    n = max(bump.versions(frozen))
    p = t / f"contracts/v{n}/http.json"
    p.write_text(p.read_text() + " ")
    expect(any(f"v{n}/http.json: differs" in w for w in bump.check(t)), "--check: a hand-edited frozen file fails")
    p.unlink()
    expect(any(f"v{n}/http.json: missing" in w for w in bump.check(t)), "--check: a missing frozen file fails")
    (t / f"contracts/v{n + 1}").mkdir()
    expect(any(f"v{n + 1}/: no row" in w for w in bump.check(t)), "--check: a version directory without a row fails")



def git(cwd: Path, *args: str) -> str:
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args], cwd=cwd,
                          check=True, capture_output=True, text=True).stdout.strip()


with tempfile.TemporaryDirectory() as d:
    # Main's ref (tools/mainref.py) in a kernel clone and in a lane clone whose only remote is a transport repository
    # cloned single-branch from a lane branch: the configured refspec never fetches main there.
    t = Path(d)
    up = t / "upstream"
    up.mkdir()
    git(up, "init", "-q", "-b", "main")
    (up / "contracts").mkdir()
    (up / "contracts/frozen.yaml").write_text("versions:\n  - version: 1\n")
    git(up, "add", "-A")
    git(up, "commit", "-qm", "main")
    git(up, "branch", "lane/x")
    kernel = t / "kernel"
    git(t, "clone", "-q", str(up), str(kernel))
    expect(mainref.main_ref(kernel, env={}) == "origin/main", "mainref: a kernel clone uses origin/main")
    lane = t / "lane"
    git(t, "clone", "-q", "--single-branch", "-b", "lane/x", str(up), str(lane))
    git(lane, "remote", "rename", "origin", "transport")
    try:
        mainref.main_ref(lane, env={})
        expect(False, "mainref: a lane clone without main stops")
    except mainref.NoMainRef as e:
        expect("KERNEL_MAIN_REF" in str(e), f"mainref: a lane clone without main stops with the fix ({e})")
    env = {"KERNEL_MAIN_REMOTE": "transport"}
    expect(mainref.main_ref(lane, fetch=True, env=env) == "transport/main",
           "mainref --fetch: an explicit refspec fetches main into a single-branch clone")
    expect(mainref.main_ref(lane, env={}) == "transport/main", "mainref: the clone's only <remote>/main is used")
    expect(mainref.main_ref(lane, env={"KERNEL_MAIN_REF": "transport/main"}) == "transport/main",
           "mainref: KERNEL_MAIN_REF wins")
    try:
        mainref.main_ref(lane, env={"KERNEL_MAIN_REF": "nowhere/main"})
        expect(False, "mainref: a KERNEL_MAIN_REF that does not resolve stops")
    except mainref.NoMainRef:
        expect(True, "mainref: a KERNEL_MAIN_REF that does not resolve stops")
    git(lane, "remote", "add", "other", str(up))
    git(lane, "fetch", "-q", "other", "+refs/heads/main:refs/remotes/other/main")
    try:
        mainref.main_ref(lane, env={})
        expect(False, "mainref: two remotes with a main and no origin: no guess")
    except mainref.NoMainRef as e:
        expect("several remotes" in str(e), "mainref: two remotes with a main and no origin: no guess")
    # own_versions reads main's frozen.yaml through that ref: the branch's version 2 is its own.
    (lane / "contracts/frozen.yaml").write_text("versions:\n  - version: 1\n  - version: 2\n")
    expect(bump.own_versions(lane, "transport/main") == [2], "own_versions reads main through the resolved ref")
    # --differs (regen's run_if for the contract generator), both ways, and with no main ref at all.
    env = {"KERNEL_MAIN_REF": "transport/main"}
    expect(bump.differs(lane, env) == 0, "--differs: 0 (redo) when the branch added a version")
    git(lane, "checkout", "-q", "--", "contracts/frozen.yaml")
    expect(bump.differs(lane, env) == 1, "--differs: 1 (skip) when frozen.yaml is main's")
    expect(bump.differs(lane, {"KERNEL_MAIN_REF": "nowhere/main"}) == 0,
           "--differs: 0 with no main ref, so the redo runs and stops loudly")
    (lane / "contracts/vnext").mkdir()
    expect(bump.differs(lane, env) == 1, "--differs: 1 for a vnext alone (no redo: the queue numbers it)")
    (lane / "contracts/vnext").rmdir()
    # A stale main is really advanced by --fetch: main moves upstream after the lane fetched it.
    old = git(lane, "rev-parse", "transport/main")
    (up / "contracts/frozen.yaml").write_text("versions:\n  - version: 1\n  - version: 2\n")
    git(up, "commit", "-qam", "main gains version 2")
    new = git(up, "rev-parse", "main")
    for e in ({"KERNEL_MAIN_REF": "transport/main"}, {"KERNEL_MAIN_REF": "refs/remotes/transport/main"},
              {"KERNEL_MAIN_REMOTE": "transport"}):
        git(lane, "update-ref", "refs/remotes/transport/main", old)
        ref = mainref.main_ref(lane, fetch=True, env=e)
        expect(git(lane, "rev-parse", ref) == new != old, f"--fetch advances a stale main ({e})")
    # The fetched main is what own_versions compares with: main's version 2 is not the branch's own.
    expect(bump.own_versions(lane, "transport/main") == [], "after the fetch, main's new version is not the branch's")
    # A given ref that cannot be fetched is refused with --fetch (it could be a stale main): a local branch, a sha,
    # a remote that does not answer.
    git(lane, "branch", "-f", "main", old)
    for e, why in (({"KERNEL_MAIN_REF": "main"}, "a local branch"), ({"KERNEL_MAIN_REF": old}, "a sha")):
        try:
            mainref.main_ref(lane, fetch=True, env=e)
            expect(False, f"--fetch refuses {why}")
        except mainref.NoMainRef as x:
            expect("cannot be fetched" in str(x), f"--fetch refuses {why} ({x})")
    git(lane, "remote", "add", "gone", str(t / "no-such-repo"))
    git(lane, "update-ref", "refs/remotes/gone/main", old)
    try:
        mainref.main_ref(lane, fetch=True, env={"KERNEL_MAIN_REF": "gone/main"})
        expect(False, "--fetch stops when the fetch fails")
    except mainref.NoMainRef as x:
        expect("fetch" in str(x), "--fetch stops when the fetch fails (never uses the stale gone/main)")

with tempfile.TemporaryDirectory() as d:
    # A lane clone with one remote, `transport`, and no env: --fetch falls back to transport/main as --differs does.
    t = Path(d)
    up = t / "upstream"
    up.mkdir()
    git(up, "init", "-q", "-b", "main")
    (up / "f").write_text("x\n")
    git(up, "add", "-A")
    git(up, "commit", "-qm", "main")
    git(up, "branch", "lane/x")
    lane = t / "lane"
    git(t, "clone", "-q", "--single-branch", "-b", "lane/x", str(up), str(lane))
    git(lane, "remote", "rename", "origin", "transport")
    expect(mainref.main_ref(lane, fetch=True, env={}) == "transport/main",
           "--fetch with no env and only a transport remote: transport/main")

print(f"\ncontract bump self-test: {len(FAILS)} failure(s)")
sys.exit(1 if FAILS else 0)
