#!/usr/bin/env python3
"""Bump the contract: freeze the current surface as main's newest version + 1 (docs/contract-v1.md, "Versioning").

    tools/contract/bump.py            # needs KERNEL_TEST_DB (two of the bless tests use the database)
    tools/contract/bump.py --redo     # after a conflict in contracts/: take main's contracts, then bump again
    tools/contract/bump.py --check    # read-only, seconds: every frozen file matches its row, no version without one
    tools/contract/bump.py --differs  # exit 0 when contracts/frozen.yaml differs from main's (regen's run_if)

"Main" is kernel main as tools/mainref.py resolves it: origin/main by default; in a lane clone whose remote is the
transport repository, KERNEL_MAIN_REF or KERNEL_MAIN_REMOTE, or the clone's only `<remote>/main`.

What it does:
  1. Reads the newest version n of contracts/frozen.yaml (with --redo: main's, after dropping this branch's own
     versions, so the number is never picked by hand).
  2. Runs the three contract tests with CONTRACT_BLESS=1; each one whose file changed writes contracts/v<n+1>/<file>.
  3. Copies every file that did not change from contracts/v<n>/, appends the row with each file's digest, and starts
     docs/contract-v<n+1>.md (what changed, who must follow: fill it in before the review).
Nothing changed: it says so and writes nothing.
"""
from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from mainref import NoMainRef, main_ref  # noqa: E402
FILES = ("surface.txt", "http.json", "http-modules.json")
# The tests that compare each file with the newest frozen version (and write v<n+1> under CONTRACT_BLESS=1).
BLESS = (
    ["cargo", "test", "-p", "fitness", "--test", "contract"],
    ["cargo", "test", "-p", "server", "--all-features", "--test", "contract_http"],
    ["cargo", "test", "-p", "server", "--all-features", "--test", "slice1", "contract_v1_module_route_envelopes"],
)


def digest(text: str) -> str:
    """FNV-1a 64, the same as crates/fitness/src/contract.rs `digest`."""
    h = 0xCBF29CE484222325
    for b in text.encode():
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"fnv64:{h:016x}"


def versions(frozen: str) -> list[int]:
    return [int(v) for v in re.findall(r"(?m)^  - version: (\d+)$", frozen)]


def row(n: int, root: Path) -> str:
    lines = [f"  - version: {n}", "    files:"]
    for f in FILES:
        lines.append(f'      {f}: "{digest((root / f"contracts/v{n}/{f}").read_text())}"')
    return "\n".join(lines) + "\n"


def finish(root: Path, n: int, notes: str = "") -> list[str]:
    """After the bless tests: fill contracts/v<n+1>/ from v<n>, add the row, write the document (the branch's own
    notes, renumbered, when --redo kept them; else a start). Returns what it did."""
    new, old = root / f"contracts/v{n + 1}", root / f"contracts/v{n}"
    if not new.is_dir():
        return []
    done = []
    for f in FILES:
        if not (new / f).exists():
            shutil.copyfile(old / f, new / f)
            done.append(f"copied unchanged {f} from v{n}")
    frozen = root / "contracts/frozen.yaml"
    text = frozen.read_text()
    if not text.endswith("\n"):
        text += "\n"
    frozen.write_text(text + row(n + 1, root))
    done.append(f"added version {n + 1} to contracts/frozen.yaml")
    doc = root / f"docs/contract-v{n + 1}.md"
    if notes:
        doc.write_text(renumber(notes, n + 1))
        done.append(f"kept this branch's contract notes as docs/contract-v{n + 1}.md")
    elif not doc.exists():
        changed = [f for f in FILES if (new / f).read_text() != (old / f).read_text()]
        doc.write_text(f"# Contract v{n + 1}\n\nFrozen by `tools/contract/bump.py` from v{n}. Changed: "
                       + ", ".join(f"`{f}`" for f in changed) + ".\n\n## What changed\n\nTODO before review.\n\n"
                       "## Who must follow\n\nTODO before review.\n")
        done.append(f"started docs/contract-v{n + 1}.md (fill in what changed and who must follow)")
    return done


def check(root: Path) -> list[str]:
    """What is wrong with contracts/ as committed: a frozen file whose digest is not its row's (a hand edit or a
    hand merge), a row whose file is missing, a version directory without a row. Reads files only."""
    frozen = (root / "contracts/frozen.yaml").read_text()
    rows = re.findall(r'(?m)^  - version: (\d+)\n    files:\n((?:      .*\n)+)', frozen)
    wrong = []
    for v, files in rows:
        for f, d in re.findall(r'      ([\w.-]+): "([^"]+)"', files):
            p = root / f"contracts/v{v}/{f}"
            if not p.exists():
                wrong.append(f"contracts/v{v}/{f}: missing (frozen.yaml has a row for it)")
            elif digest(p.read_text()) != d:
                wrong.append(f"contracts/v{v}/{f}: differs from its frozen digest {d}")
    listed = {int(v) for v, _ in rows}
    for p in sorted((root / "contracts").glob("v*")):
        if p.is_dir() and re.fullmatch(r"v\d+", p.name) and int(p.name[1:]) not in listed:
            wrong.append(f"contracts/{p.name}/: no row in contracts/frozen.yaml")
    return wrong


def main_frozen(root: Path, ref: str) -> str:
    return subprocess.run(["git", "show", f"{ref}:contracts/frozen.yaml"], cwd=root, capture_output=True,
                          text=True, check=True).stdout


def own_versions(root: Path, ref: str) -> list[int]:
    """Versions this branch added on top of main (`ref`)."""
    main = main_frozen(root, ref)
    mine = versions((root / "contracts/frozen.yaml").read_text())
    return [v for v in mine if v not in versions(main)]


def differs(root: Path, env: dict | None = None) -> int:
    """--differs: 0 when contracts/frozen.yaml differs from main's (regen then runs --redo), 1 when it is main's.
    With no main ref: 0, so the redo runs, fetches main and stops loudly if that fails too (never a silent skip)."""
    try:
        ref = main_ref(root, env=env)
    except NoMainRef as e:
        print(f"bump.py --differs: {e}; assuming it differs", file=sys.stderr)
        return 0
    return 0 if main_frozen(root, ref) != (root / "contracts/frozen.yaml").read_text() else 1


def take_notes(root: Path, own: list[int]) -> str:
    """Removes this branch's own versions (files and documents) and returns the documents' text, oldest first."""
    texts = []
    for v in sorted(own):
        shutil.rmtree(root / f"contracts/v{v}", ignore_errors=True)
        doc = root / f"docs/contract-v{v}.md"
        if doc.exists():
            texts.append(doc.read_text())
            doc.unlink()
    return "\n".join(texts)


def renumber(notes: str, n: int) -> str:
    """Only the version number of each `# Contract v<k>` title changes; every other line is kept."""
    return re.sub(r"(?m)^(# Contract v)\d+", rf"\g<1>{n}", notes)


def redo(root: Path) -> str:
    """Take main's contracts, keeping this branch's contract notes to renumber. Returns the notes."""
    ref = main_ref(root, fetch=True)
    notes = take_notes(root, own_versions(root, ref))
    subprocess.run(["git", "checkout", ref, "--", "contracts/"], cwd=root, check=True)
    return notes


def main(argv: list[str]) -> int:
    if "--check" in argv:
        wrong = check(ROOT)
        for w in wrong:
            print(w, file=sys.stderr)
        if wrong:
            print("contracts/ is not what bump.py froze: never edit a frozen file; on a conflict in contracts/ run "
                  "tools/contract/bump.py --redo", file=sys.stderr)
        return 1 if wrong else 0
    if "--differs" in argv:
        return differs(ROOT)
    try:
        notes = redo(ROOT) if "--redo" in argv else ""
    except NoMainRef as e:
        print(f"bump.py: {e}", file=sys.stderr)
        return 2
    if notes:  # kept on disk too, in case the bump stops before writing the document
        (ROOT / ".git/contract-bump-notes.md").write_text(notes)
    n = max(versions((ROOT / "contracts/frozen.yaml").read_text()))
    if (ROOT / f"contracts/v{n + 1}").exists():
        print(f"contracts/v{n + 1} exists already without a row: remove it (or run with --redo)", file=sys.stderr)
        return 1
    if not os.environ.get("KERNEL_TEST_DB"):
        print("set KERNEL_TEST_DB (two contract tests need the database)", file=sys.stderr)
        return 2
    env = {**os.environ, "CONTRACT_BLESS": "1"}
    for cmd in BLESS:
        subprocess.run(cmd, cwd=ROOT, env=env)  # a changed file fails its test after writing v<n+1>: expected
    done = finish(ROOT, n, notes)
    if not done:
        print(f"no contract file changed: still v{n}" +
              (" (this branch's notes are in .git/contract-bump-notes.md)" if notes else ""))
        return 0
    print("\n".join(done))
    for cmd in BLESS:  # every test must now pass against v<n+1>
        if subprocess.run(cmd, cwd=ROOT).returncode != 0:
            print(f"still red after the bump: {' '.join(cmd)}", file=sys.stderr)
            return 1
    print(f"contract v{n + 1}: commit contracts/ and docs/contract-v{n + 1}.md")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
