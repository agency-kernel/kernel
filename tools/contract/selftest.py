#!/usr/bin/env python3
"""Self-test of tools/contract/bump.py: the digest matches every row of contracts/frozen.yaml (an independent oracle:
the Rust code wrote them), and finish() turns a blessed v<n+1> into a complete version in a temporary copy."""
from __future__ import annotations

import re
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bump  # noqa: E402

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
    (t / f"contracts/v{n + 1}").mkdir()
    (t / f"contracts/v{n + 1}/http.json").write_text("{\"planted\": true}\n")
    bump.finish(t, n)
    new = t / f"contracts/v{n + 1}"
    expect(sorted(p.name for p in new.iterdir()) == sorted(bump.FILES), "unchanged files are copied into the new version")
    after = (t / "contracts/frozen.yaml").read_text()
    expect(bump.versions(after) == bump.versions(frozen) + [n + 1], f"the row is version {n + 1}, main's newest + 1")
    expect(f'http.json: "{bump.digest(chr(123) + chr(34) + "planted" + chr(34) + ": true}" + chr(10))}"' in after,
           "the new row carries the blessed file's digest")
    doc = (t / f"docs/contract-v{n + 1}.md").read_text()
    expect("`http.json`" in doc and "surface.txt" not in doc, "the document names only the changed file")

with tempfile.TemporaryDirectory() as d:
    # --redo keeps the branch's notes: its v3 (one section per branch) becomes v4 when main took v3 first.
    t = Path(d)
    (t / "contracts/v3").mkdir(parents=True)
    (t / "docs").mkdir()
    (t / "docs/contract-v3.md").write_text("# Contract v3\n\n## pilot gate 1\n\nRoles added (see contract v2).\n")
    notes = bump.take_notes(t, [3])
    expect(not (t / "contracts/v3").exists() and not (t / "docs/contract-v3.md").exists(),
           "--redo removes the branch's own version")
    for f in bump.FILES:
        (t / "contracts/v3").mkdir(exist_ok=True)
        (t / f"contracts/v3/{f}").write_text(f"main {f}\n")
    (t / "contracts/frozen.yaml").write_text("versions:\n" + "".join(
        f"  - version: {v}\n    files:\n" for v in (1, 2)) + bump.row(3, t))
    (t / "contracts/v4").mkdir()
    (t / "contracts/v4/http.json").write_text("branch\n")
    bump.finish(t, 3, notes)
    doc = (t / "docs/contract-v4.md").read_text()
    expect(doc == "# Contract v4\n\n## pilot gate 1\n\nRoles added (see contract v2).\n",
           f"a planted note survives --redo as v4, only the title renumbered ({doc!r})")
    expect(bump.renumber("# Contract v3\nA\n# Contract v5\nB\n", 6) == "# Contract v6\nA\n# Contract v6\nB\n",
           "several notes merge into one document, titles renumbered")

with tempfile.TemporaryDirectory() as d:
    # --check (what tools/regen.sh --check runs): the tree passes; a hand edit, a lost file and a version without a
    # row each fail, by name.
    t = Path(d)
    shutil.copytree(ROOT / "contracts", t / "contracts")
    expect(bump.check(t) == [], f"--check: the committed contracts pass ({bump.check(t)})")
    n = max(bump.versions(frozen))
    p = t / f"contracts/v{n}/http.json"
    p.write_text(p.read_text() + " ")
    expect(any(f"v{n}/http.json: differs" in w for w in bump.check(t)), "--check: a hand-edited frozen file fails")
    p.unlink()
    expect(any(f"v{n}/http.json: missing" in w for w in bump.check(t)), "--check: a missing frozen file fails")
    (t / f"contracts/v{n + 1}").mkdir()
    expect(any(f"v{n + 1}/: no row" in w for w in bump.check(t)), "--check: a version directory without a row fails")

print(f"\ncontract bump self-test: {len(FAILS)} failure(s)")
sys.exit(1 if FAILS else 0)
