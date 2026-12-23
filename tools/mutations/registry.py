#!/usr/bin/env python3
"""The mutation registry (rule S13): every entry of tests/mutations.d/*.yaml, in one deterministic order.

One file per area (ADR 028 point 3, no shared append-only files): a branch adds its entries to its area's file or a
new one, so branches working in different areas never edit the same file. Read by scripts/mutate.sh,
tools/ci/changes.py and tools/ci/selftest.py; crates/fitness/tests/mutations_cited.rs reads the same directory.

`load(path)` takes the directory or one file (the self-tests' planted lists). A directory holds only `*.yaml` files
and `README.md`: any other entry (a `.yml`, a subdirectory) is refused, so no file of entries is silently skipped.
Every file needs `format: mutations/1` and a non-empty `mutations` list. Entries come in file-name order, then in
their order within the file (the nightly's shards regroup them: shards.py). An id in two places is refused, naming both.
A repeated mapping key at any depth (two top-level `mutations:` keys, or a field given twice in one entry) is refused
with its file, key and line: plain `yaml.safe_load` keeps only the last one, silently dropping the first.

CLI: registry.py [PATH] prints the entries as JSON lines (default PATH: tests/mutations.d).
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
DEFAULT = ROOT / "tests/mutations.d"
FORMAT = "mutations/1"
ALLOWED_OTHER = {"README.md"}


class RegistryError(Exception):
    pass


class _UniqueKeyLoader(yaml.SafeLoader):
    """SafeLoader that refuses a mapping key given twice (at any depth) instead of keeping the last value."""

    def construct_mapping(self, node, deep=False):
        if isinstance(node, yaml.MappingNode):
            seen = {}
            for key_node, _ in node.value:
                key = self.construct_object(key_node, deep=True)
                try:
                    first = seen.get(key)
                except TypeError:  # an unhashable key: SafeLoader refuses it below with its own error
                    continue
                line = key_node.start_mark.line + 1
                if first is not None:
                    raise RegistryError(f"{key_node.start_mark.name}:{line}: key `{key}` repeated (first on line {first})")
                seen[key] = line
        return super().construct_mapping(node, deep=deep)


def _parse(f: Path):
    """The YAML document in `f`; a repeated mapping key raises RegistryError naming file, key and line."""
    loader = _UniqueKeyLoader(f.read_text(encoding="utf-8"))
    loader.name = str(f)
    try:
        return loader.get_single_data()
    finally:
        loader.dispose()


def files(path: Path) -> list[Path]:
    """The files of the registry at `path`, in load order."""
    if path.is_file():
        return [path]
    if not path.is_dir():
        raise RegistryError(f"{path}: no such file or directory")
    out = []
    for p in sorted(path.iterdir(), key=lambda p: p.name):
        if p.name in ALLOWED_OTHER:
            continue
        if not (p.is_file() and p.suffix == ".yaml"):
            raise RegistryError(f"{p}: only *.yaml files (and README.md) belong in {path}")
        out.append(p)
    if not out:
        raise RegistryError(f"{path}: no *.yaml file")
    return out


def load_with_source(path: Path) -> list[tuple[Path, dict]]:
    """(file, entry) for every entry, in load order; refuses a bad format and a duplicate id."""
    out, seen = [], {}
    for f in files(Path(path)):
        doc = _parse(f)
        if not isinstance(doc, dict) or doc.get("format") != FORMAT:
            raise RegistryError(f"{f}: format must be {FORMAT}")
        entries = doc.get("mutations")
        if not isinstance(entries, list) or not entries:
            raise RegistryError(f"{f}: `mutations` must be a non-empty list")
        for m in entries:
            if not isinstance(m, dict):
                raise RegistryError(f"{f}: every mutation is a mapping")
            mid = m.get("id")
            if mid in seen:
                raise RegistryError(f"mutation {mid} listed twice: {seen[mid].name} and {f.name}")
            seen[mid] = f
            out.append((f, m))
    return out


def load(path: Path = DEFAULT) -> list[dict]:
    return [m for _, m in load_with_source(path)]


def main(argv: list[str]) -> int:
    path = Path(argv[0]) if argv else DEFAULT
    try:
        entries = load(path)
    except (RegistryError, yaml.YAMLError) as e:
        print(f"mutation registry: {e}", file=sys.stderr)
        return 2
    for m in entries:
        print(json.dumps(m))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
