#!/usr/bin/env python3
"""Numbers a branch's placeholders when the merge queue lands it (lane P1: no branch ever renumbers by hand).

A branch adds a migration as `crates/kernel/migrations/NEXT_<slug>.sql` and a contract version as `contracts/vnext/`
with `docs/contract-vnext.md`. The queue merges it with main (queue.py build_merge), then calls `renumber` on the
merge's tree: each placeholder takes the next free number on main, in slug order, and what depends on the number is
rewritten in the same tree (so the merge commit the checks test is the one that lands, already numbered):

- the migration file is renamed `NNNN_<slug>.sql` (main's newest + 1, four digits), and every file the branch
  changed that names `NEXT_<slug>.sql` names the new file (never a file the branch did not touch); its line is appended to `crates/kernel/generated/migrations.lock` (GO2: a
  placeholder is never locked, the numbered migration is, once);
- the tenant schema's header (`-- Newest migration when written:`) names the newest numbered migration;
- `contracts/vnext/` becomes `contracts/v<n+1>/` (n: main's newest), its row (each file's digest) is appended to
  `contracts/frozen.yaml`, `docs/contract-vnext.md` becomes `docs/contract-v<n+1>.md` (title and its own `contracts/vnext/` paths renumbered;
  no other file is rewritten: the contract tools name `vnext` on purpose), its generated diff section, when it has
  one, written again from main's newest version to the one that lands. When main
  froze a version after the branch's base, each file is merged three ways (base version, main's newest, vnext); a
  file both changed in overlapping lines is refused (rebase and run tools/contract/bump.py again).

A placeholder on main itself (it came around the queue) that the merge still has stops the landing but keeps the
approval tag (`main-placeholder`); a branch that removes it lands. Refused (the queue does not land, the approval tag
is deleted, `unnumbered`): a numbered migration the branch adds (numbers are the queue's; only the rename of a
placeholder main carries is let through); a stale placeholder
(its slug or its text already landed as a numbered migration: the branch carries a migration that landed); a number
that would reach 9999 (the placement upgrade's); a `docs/contract-vnext.md` without `contracts/vnext/` or the
reverse; a file under `contracts/vnext/` that is not a contract file; a malformed placeholder name; a contract file
changed by both. `placeholders(tree)` lists what is left, and the queue refuses to test or land a tree with any.

Pure git plumbing on tree objects (no checkout, no machine config): the same inputs give the same tree everywhere.
Python 3.9 compatible, like queue.py.
"""
from __future__ import annotations

import hashlib
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "tools" / "contract"))
import bump  # noqa: E402  (digest, FILES, renumber: the contract tool's own helpers)

MIGRATIONS = "crates/kernel/migrations/"
LOCK = "crates/kernel/generated/migrations.lock"
SCHEMA = "crates/kernel/generated/tenant_tables.sql"
NEWEST = "-- Newest migration when written: "
UPGRADE = "9999_"
LAST = 9999  # a numbered migration stays below the placement upgrade (UPGRADE)
NEXT_MIGRATION = re.compile(r"\A" + re.escape(MIGRATIONS) + r"NEXT_([a-z0-9_]+)\.sql\Z")
NUMBERED = re.compile(r"\A" + re.escape(MIGRATIONS) + r"(\d+)_(.+)\.sql\Z")
NEXT_DIR = "contracts/vnext/"
NEXT_DOC = "docs/contract-vnext.md"
FROZEN = "contracts/frozen.yaml"


class Refused(Exception):
    """The branch cannot be numbered as it is: it needs a rebase or a fix, never a retry."""


class MainHasPlaceholder(Refused):
    """Main itself carries a placeholder (it came around the queue). Not the branch's fault: the queue keeps its tag,
    and a branch that removes the placeholder (renames it NNNN_<slug>.sql) still lands."""


ISOLATED = {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}


def _run(args: list, input: bytes | None = None, env: dict | None = None, check: bool = True) -> bytes:
    """git on bytes: no newline translation (a CRLF file stays CRLF), no decoding of file contents."""
    p = subprocess.run(["git", *args], capture_output=True, input=input, env={**os.environ, **ISOLATED, **(env or {})})
    if check and p.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} failed ({p.returncode}): {p.stderr.decode(errors='replace').strip()}")
    return p.stdout


def _git(*args: str, env: dict | None = None, check: bool = True) -> str:
    return _run(list(args), env=env, check=check).decode()


class Tree:
    """A tree object read through git, with edits applied on a private index when written. Contents are bytes;
    `read` decodes the files the numbering itself owns (UTF-8, else Refused), `containing` skips any other file
    that is not UTF-8 text (binary, a symbolic link, a submodule)."""

    def __init__(self, tree: str):
        self.tree = tree
        self.modes: dict = {}
        for row in _run(["ls-tree", "-r", "-z", tree]).split(b"\0"):
            if row:
                meta, path = row.split(b"\t", 1)
                self.modes[path.decode()] = meta.split(b" ")[0].decode()
        self.edits: dict = {}  # path -> new bytes, or None: removed

    def has(self, path: str) -> bool:
        if path in self.edits:
            return self.edits[path] is not None
        return path in self.modes

    def read_bytes(self, path: str) -> bytes:
        if path in self.edits:
            data = self.edits[path]
            if data is None:
                raise Refused(f"{path} is missing")
            return data
        if path not in self.modes:
            raise Refused(f"{path} is missing")
        return _run(["cat-file", "blob", f"{self.tree}:{path}"])

    def read(self, path: str) -> str:
        try:
            return self.read_bytes(path).decode("utf-8")
        except UnicodeDecodeError:
            raise Refused(f"{path} is not UTF-8 text") from None

    def write(self, path: str, text: str) -> None:
        self.edits[path] = text.encode("utf-8")

    def write_bytes(self, path: str, data: bytes) -> None:
        self.edits[path] = data

    def move(self, old: str, new: str) -> None:
        """Rename a file, keeping its bytes and its mode (an executable placeholder stays executable)."""
        data = self.read_bytes(old)
        self.modes[new] = self.modes.get(old, "100644")
        self.remove(old)
        self.write_bytes(new, data)

    def remove(self, path: str) -> None:
        self.edits[path] = None

    def listing(self) -> list:
        live = [p for p in self.modes if self.edits.get(p, b"") is not None]
        return sorted(set(live) | {p for p, t in self.edits.items() if t is not None})

    def containing(self, token: str, scope: set) -> list:
        """Text files of `scope` that contain `token` (fixed string), after the edits so far. A file that is not a
        regular UTF-8 text file is never rewritten."""
        hits = []
        for p in sorted(scope):
            if not self.has(p) or self.modes.get(p, "100644") not in ("100644", "100755"):
                continue
            try:
                if token in self.read_bytes(p).decode("utf-8"):
                    hits.append(p)
            except UnicodeDecodeError:
                continue
        return hits

    def save(self) -> str:
        if not self.edits:
            return self.tree
        with tempfile.TemporaryDirectory() as d:
            env = {"GIT_INDEX_FILE": str(Path(d) / "index")}
            _git("read-tree", self.tree, env=env)
            for path in sorted(self.edits):
                data = self.edits[path]
                if data is None:
                    _git("update-index", "--force-remove", "--", path, env=env)
                else:
                    blob = _run(["hash-object", "-w", "--stdin"], input=data).decode().strip()
                    mode = self.modes.get(path, "100644")
                    _git("update-index", "--add", "--cacheinfo", f"{mode},{blob},{path}", env=env)
            return _git("write-tree", env=env).strip()


def placeholders(tree: Tree) -> list[str]:
    """Every placeholder in the tree: placeholder migrations (any `NEXT_*.sql` name), the contract's vnext files
    and its document. Empty on main, and on every tree the queue tests or lands."""
    return [p for p in tree.listing()
            if p.startswith(MIGRATIONS + "NEXT_") or p.startswith(NEXT_DIR) or p == NEXT_DOC]


def _rewrite(tree: Tree, old: str, new: str, scope: set) -> None:
    for p in tree.containing(old, scope):
        tree.write(p, tree.read(p).replace(old, new))


def _migrations(tree: Tree, scope: set) -> list[str]:
    changes = []
    paths = tree.listing()
    nexts = sorted(p for p in paths if p.startswith(MIGRATIONS + "NEXT_"))
    if not nexts:
        return changes
    numbered = {}
    for p in paths:
        m = NUMBERED.match(p)
        if m and not p[len(MIGRATIONS):].startswith(UPGRADE):
            numbered[p] = (int(m.group(1)), m.group(2))
    landed_texts = {tree.read_bytes(p): p for p in numbered}
    n = max((num for num, _ in numbered.values()), default=0)
    new_names = []
    for p in nexts:
        m = NEXT_MIGRATION.match(p)
        if not m:
            raise Refused(f"{p}: a placeholder migration is NEXT_<slug>.sql, the slug lowercase letters, digits and _")
        slug = m.group(1)
        same = [q for q, (_, s) in numbered.items() if s == slug]
        if same:
            raise Refused(f"{p} is stale: {same[0][len(MIGRATIONS):]} already landed with that name (rebase on main "
                          f"and drop the placeholder, or give a new migration another slug)")
        text = tree.read_bytes(p)
        if text in landed_texts:
            raise Refused(f"{p} is stale: its text landed as {landed_texts[text][len(MIGRATIONS):]} (rebase on main "
                          f"and drop the placeholder; a new migration whose text repeats a landed one byte for byte "
                          f"names its change in a leading comment)")
        n += 1
        if n >= LAST:
            raise Refused(f"{p} would take {n:04d}: the numbers stop below {LAST} ({UPGRADE}* is the placement "
                          f"upgrade, always last); main's newest numbered migration leaves no room")
        name = f"{n:04d}_{slug}.sql"
        tree.move(p, MIGRATIONS + name)
        _rewrite(tree, f"NEXT_{slug}.sql", name, scope)
        new_names.append(name)
        changes.append(f"NEXT_{slug}.sql -> {name}")
    if tree.has(LOCK):
        lock = tree.read(LOCK)
        lock = lock if lock.endswith("\n") or not lock else lock + "\n"
        for name in new_names:
            lock += f"{name} {hashlib.sha256(tree.read_bytes(MIGRATIONS + name)).hexdigest()}\n"
        tree.write(LOCK, lock)
    if tree.has(SCHEMA):
        schema = tree.read(SCHEMA)
        newer = re.sub(r"(?m)^" + re.escape(NEWEST) + r".*$", NEWEST + new_names[-1], schema, count=1)
        if newer != schema:
            tree.write(SCHEMA, newer)
    return changes


def _versions(frozen: str) -> list[int]:
    return bump.versions(frozen)


def _merge3(base: bytes, ours: bytes, theirs: bytes, what: str) -> bytes:
    """Three-way merge of one contract file (git merge-file, no machine config); Refused on overlapping changes.
    On bytes: line endings (CRLF) are kept as they are."""
    with tempfile.TemporaryDirectory() as d:
        files = []
        for name, data in (("main", ours), ("base", base), ("branch", theirs)):
            f = Path(d) / name
            f.write_bytes(data)
            files.append(str(f))
        p = subprocess.run(["git", "merge-file", "-p", "-q", *files], capture_output=True,
                           env={**os.environ, **ISOLATED})
    if p.returncode != 0:
        raise Refused(f"{what}: main froze a change to the same lines after this branch's base: rebase on main and "
                      f"run tools/contract/bump.py again")
    return p.stdout


def _contracts(tree: Tree, base_tree: Tree | None) -> list[str]:
    has_dir = any(p.startswith(NEXT_DIR) for p in tree.listing())
    has_doc = tree.has(NEXT_DOC)
    if not has_dir and not has_doc:
        return []
    if has_dir != has_doc:
        raise Refused(f"{NEXT_DIR} and {NEXT_DOC} go together (tools/contract/bump.py writes both): one is missing")
    frozen = tree.read(FROZEN)
    n = max(_versions(frozen))
    b = max(_versions(base_tree.read(FROZEN))) if base_tree and base_tree.has(FROZEN) else n
    new = n + 1
    if tree.has(f"docs/contract-v{new}.md") or any(p.startswith(f"contracts/v{new}/") for p in tree.listing()):
        raise Refused(f"contracts/v{new} exists already without a row in {FROZEN}")
    extra = [p for p in tree.listing() if p.startswith(NEXT_DIR) and p[len(NEXT_DIR):] not in bump.FILES]
    if extra:
        raise Refused(f"{extra[0]} is not a contract file (a version holds {', '.join(bump.FILES)} only): move it "
                      f"out of {NEXT_DIR}")
    row = [f"  - version: {new}", "    files:"]
    for f in bump.FILES:
        if not tree.has(NEXT_DIR + f):
            raise Refused(f"{NEXT_DIR}{f} is missing (tools/contract/bump.py writes every file)")
        tree.read(NEXT_DIR + f)  # UTF-8 text, else Refused
        mine = tree.read_bytes(NEXT_DIR + f)
        if b != n:
            was, main = tree.read_bytes(f"contracts/v{b}/{f}"), tree.read_bytes(f"contracts/v{n}/{f}")
            if mine == was:
                mine = main
            elif main != was:
                mine = _merge3(was, main, mine, f"{NEXT_DIR}{f} (from v{b}) and contracts/v{n}/{f}")
        tree.write_bytes(f"contracts/v{new}/{f}", mine)
        row.append(f'      {f}: "{bump.digest(tree.read(f"contracts/v{new}/{f}"))}"')
    for p in [p for p in tree.listing() if p.startswith(NEXT_DIR)]:
        tree.remove(p)
    tree.write(FROZEN, (frozen if frozen.endswith("\n") else frozen + "\n") + "\n".join(row) + "\n")
    doc = bump.renumber(tree.read(NEXT_DOC), new)
    doc = doc.replace(NEXT_DIR, f"contracts/v{new}/").replace("contract-vnext.md", f"contract-v{new}.md")
    if bump.DIFF_START in doc:  # the branch computed it from its own base: say what this version changes on main
        was, now = ({f: tree.read(f"contracts/v{v}/{f}") for f in bump.FILES} for v in (n, new))
        doc = bump.with_diff(doc, bump.diff_section(f"v{n}", f"v{new}", was, now))
    tree.write(f"docs/contract-v{new}.md", doc)
    tree.remove(NEXT_DOC)
    return [f"contracts/vnext -> v{new}" + (f" (merged with v{n}, branch based on v{b})" if b != n else "")]


def renumber(tree: str, base: str, head: str) -> tuple[str, list[str]]:
    """The merge tree with every placeholder numbered, and what changed (empty: the tree is returned as it is).
    `base` is main (the merge's first parent), `head` the branch."""
    main = Tree(base + "^{tree}")
    t = Tree(tree)
    # A placeholder main carries (it came around the queue) and the merge still has: refused, the tag kept. A branch
    # that removes it (the fix: rename it NNNN_<slug>.sql) merges without it and lands.
    left = [p for p in placeholders(main) if t.has(p)]
    if left:
        raise MainHasPlaceholder(f"main has a placeholder ({left[0]}): placeholders never land; the approval waits "
                                 f"until a branch that renames it lands")
    fork = _git("merge-base", base, head, check=False).strip()
    # Numbers are the queue's: a numbered migration the branch adds (relative to the merge base) is refused, whether
    # or not it has placeholders too. The one exception renames a placeholder main carries (the main-placeholder fix).
    added = [p for p in _git("diff", "--name-only", "-z", "--no-renames", "--diff-filter=A", fork or base, head)
             .split("\0") if NUMBERED.match(p)]
    for p in added:
        slug = NUMBERED.match(p).group(2)
        if not main.has(f"{MIGRATIONS}NEXT_{slug}.sql"):
            raise Refused(f"{p} is numbered by hand: name it {MIGRATIONS}NEXT_{slug}.sql and the queue numbers it "
                          f"at landing")
    if not placeholders(t):
        return tree, []
    # The files the branch changed: only those may name a placeholder that gets rewritten.
    scope = set(p for p in _git("diff", "--name-only", "-z", "--no-renames", fork or base, head).split("\0") if p)
    changes = _migrations(t, scope) + _contracts(t, Tree(fork + "^{tree}") if fork else None)
    left = placeholders(t)
    if left:
        raise Refused(f"a placeholder is left after numbering: {left[0]}")
    return t.save(), changes


if __name__ == "__main__":
    # renumber.py <tree> <base> <head>: prints the numbered tree and the changes (for a look by hand).
    try:
        out, done = renumber(*sys.argv[1:4])
    except Refused as e:
        print(f"refused: {e}", file=sys.stderr)
        sys.exit(1)
    print(out)
    print("\n".join(done))
