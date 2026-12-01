#!/usr/bin/env python3
"""`fails_with` must name the wall's own assertion (rule S13, wall checklist "Known misses"): run by
`scripts/mutate.sh --check`, so by the pre-commit hook and ci.yml's `check` job.

Two refusals, over the whole registry (tests/mutations.d/*.yaml, or MUTATE_LIST):
  generic  a `fails_with` that matches a line any failing test prints, whatever it tests: `left == right`, the
           `left:` / `right:` value lines of a failing assert_eq or assert_ne, `panicked`, `test result: FAILED`,
           `not ok`, `AssertionError`... (GENERIC below). An alternation with one such branch matches too, so it is
           refused as well. A mutant would count as caught when any assertion of the run fails.
           An alternative that is only an HTTP status (`409`, `/move: 409`, `POST /v1/x: 409`) is refused too: every
           refusal with that status prints it.
  shared   two entries with the same `fails_with`: one of them would count as caught on the other's assertion.
Matching is `grep -E` line by line, exactly as scripts/mutate.sh matches the mutant's output; a pattern grep -E
refuses is refused here too.

Entries that broke a rule before this check are listed in fails_with_allow.yaml (counted exceptions, by id). A listed
id that no longer breaks its rule is refused too, so the list only shrinks; a new entry is never listed.

CLI: fails_with.py [PATH]   (default PATH: tests/mutations.d; exit 1 with one line per problem)
"""
from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

import yaml

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import registry  # noqa: E402

ALLOW = HERE / "fails_with_allow.yaml"

# Lines a failing test prints whatever its wall: Rust assert_eq / assert_ne / assert / panic and the cargo test
# summary, node:test (TAP and spec reporters) with node:assert, Playwright, and the tools' self-tests. Names and values
# are the placeholders `x` and `0` / `1`, so a pattern naming a real test, value or message matches none of them.
GENERIC = [
    "thread 'tests::x' panicked at crates/x/src/lib.rs:1:1:",
    "assertion `left == right` failed",
    "assertion `left == right` failed: x",
    "assertion `left != right` failed",
    "assertion `left != right` failed: x",
    "assertion failed: `(left == right)`",
    "assertion failed: `(left != right)`",
    "assertion failed: x",
    "  left: 0",
    " right: 1",
    "  left: `0`,",
    " right: `1`",
    "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace",
    "test tests::x ... FAILED",
    "failures:",
    "    tests::x",
    "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s",
    "error: test failed, to rerun pass `-p x --lib`",
    "not ok 1 - x",
    "# fail 1",
    "✖ x (1.0ms)",
    "AssertionError [ERR_ASSERTION]: Expected values to be strictly equal:",
    "AssertionError [ERR_ASSERTION]: Expected values to be strictly deep-equal:",
    "+ actual - expected",
    "  ✘  1 [chromium] › x.spec.ts:1:1 › x (1.0s)",
    "  1 failed",
    "Error: expect(received).toBe(expected) // Object.is equality",
    "Expected: 0",
    "Received: 1",
    "FAIL  x",
    "should be refused",
    "x should be refused",
    "called `Result::unwrap_err()` on an `Ok` value",
    "called `Result::unwrap_err()` on an `Ok` value: 0",
    "called `Result::unwrap()` on an `Err` value",
    "called `Result::unwrap()` on an `Err` value: 0",
    "called `Option::unwrap()` on a `None` value",
    "unwrap_err",
]

# An alternative that is only an HTTP status, with or without its route: `409`, `/move: 409`, `POST /v1/x: 409`,
# `status 403`, `409 Conflict`. Every refusal of that kind on any route prints it, so it names no wall. Checked on the
# pattern's text (grep cannot list what a status alone matches): each top-level alternative, and the alternatives of a
# group that is a whole alternative, after escapes, bracket expressions, `.` and quantifiers are flattened.
_REASONS = ("ok|created|accepted|no content|bad request|unauthorized|forbidden|not found|method not allowed|conflict|gone"
            "|precondition failed|payload too large|content too large|unprocessable entity|unprocessable content"
            "|too many requests|internal server error|bad gateway|service unavailable")
_STATUS = re.compile(r"\s*(?:(?:GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)\s+)?(?:/\S*?(?::\s*|\s+))?"
                     r"(?:(?:HTTP\s*)?(?:status(?:\s+code)?|code)?\s*:?\s*)?[1-5][0-9][0-9]"
                     rf"(?:\s*(?:{_REASONS}))?\s*", re.IGNORECASE)


def _bracket_end(s: str, i: int) -> int:
    """Index just past the bracket expression opening at `s[i]` (`]` right after `[` or `[^` is literal)."""
    j = i + 1 + (s[i + 1:i + 2] == "^")
    j += s[j:j + 1] == "]"
    k = s.find("]", j)
    return len(s) if k < 0 else k + 1


def _split(pattern: str) -> list[str]:
    """The top-level alternatives of an ERE (`|` outside groups and bracket expressions)."""
    out, cur, depth, i = [], "", 0, 0
    while i < len(pattern):
        c = pattern[i]
        if c == "\\" and i + 1 < len(pattern):
            cur += pattern[i:i + 2]
            i += 2
            continue
        if c == "[":
            k = _bracket_end(pattern, i)
            cur += pattern[i:k]
            i = k
            continue
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        elif c == "|" and depth == 0:
            out.append(cur)
            cur = ""
            i += 1
            continue
        cur += c
        i += 1
    return out + [cur]


def _alternatives(pattern: str) -> list[str]:
    """Every alternative a match can take alone: top-level ones, and recursively those of a group that is a whole one."""
    out = []
    for b in _split(pattern):
        inner = b.strip().lstrip("^").rstrip("$")
        if inner.startswith("(") and _closes_at_end(inner):
            out.extend(_alternatives(inner[1:-1]))
        else:
            out.append(b)
    return out


def _closes_at_end(group: str) -> bool:
    """`group` starts with `(` whose matching `)` is its last character."""
    depth, i = 0, 0
    while i < len(group):
        c = group[i]
        if c == "\\":
            i += 2
            continue
        if c == "[":
            i = _bracket_end(group, i)
            continue
        depth += c == "("
        depth -= c == ")"
        if depth == 0:
            return i == len(group) - 1
        i += 1
    return False


def _flatten(alt: str) -> str:
    """An alternative's literal text: escapes dropped, bracket expressions and `.` as `x`, quantifiers and anchors gone."""
    alt = re.sub(r"\[\^?\]?[^]]*\]", "x", alt)
    alt = re.sub(r"\{[0-9,]*\}", "", alt)
    alt = re.sub(r"(?<!\\)[+*?^$()]", "", alt)
    alt = re.sub(r"(?<!\\)\.", "x", alt)
    return re.sub(r"\\(.)", r"\1", alt)


def status_only(pattern: str) -> str | None:
    """The alternative of `pattern` that is only an HTTP status, or None."""
    for alt in _alternatives(pattern):
        if _STATUS.fullmatch(_flatten(alt)):
            return alt
    return None


def generic(pattern: str) -> str | None:
    """Why `pattern` is refused as generic (the line it matches, or grep's error); None when it matches none."""
    p = subprocess.run(["grep", "-E", "-m", "1", "--", pattern], input="\n".join(GENERIC) + "\n",
                       capture_output=True, text=True)
    if p.returncode == 0:
        return f"matches the generic line {p.stdout.splitlines()[0]!r}"
    if p.returncode == 1:
        alt = status_only(pattern)
        return f"has the alternative {alt!r}, which is only an HTTP status" if alt is not None else None
    return f"is not a pattern grep -E accepts ({p.stderr.strip()})"


def load_allow(path: Path = ALLOW) -> dict[str, set[str]]:
    doc = yaml.safe_load(path.read_text(encoding="utf-8")) or {}
    out = {}
    for rule in ("generic", "shared"):
        ids = doc.get(rule) or []
        if not isinstance(ids, list) or not all(isinstance(i, str) for i in ids):
            raise registry.RegistryError(f"{path.name}: `{rule}` must be a list of mutation ids")
        if len(set(ids)) != len(ids):
            raise registry.RegistryError(f"{path.name}: `{rule}` lists an id twice")
        out[rule] = set(ids)
    return out


def problems(entries: list[tuple[Path, dict]], allow: dict[str, set[str]], whole: bool) -> list[str]:
    """One line per refusal. `whole`: the entries are the whole registry, so a listed id that is gone is stale too."""
    out = []
    ids = {m.get("id") for _, m in entries}
    by_pattern: dict[str, list[str]] = {}
    is_generic, is_shared = set(), set()
    for f, m in entries:
        mid, fw = m.get("id"), m.get("fails_with")
        if not isinstance(fw, str) or not fw:
            continue  # required field: scripts/mutate.sh refuses the entry itself
        by_pattern.setdefault(fw, []).append(mid)
        why = generic(fw)
        if why:
            is_generic.add(mid)
            if mid not in allow["generic"]:
                out.append(f"{mid} ({f.name}): fails_with /{fw}/ {why}: name the wall's own assertion message, "
                           "which no other failure prints")
    for fw, group in by_pattern.items():
        if len(group) < 2:
            continue
        is_shared.update(group)
        new = [i for i in group if i not in allow["shared"]]
        if new:
            out.append(f"{', '.join(new)}: fails_with /{fw}/ is shared with {', '.join(i for i in group if i not in new) or 'each other'}"
                       ": each entry fails on its own assertion (give the test's message the wall's name)")
    for rule, broke in (("generic", is_generic), ("shared", is_shared)):
        for mid in sorted(allow[rule] - broke):
            if mid in ids or whole:
                out.append(f"{mid}: listed under `{rule}` in {ALLOW.name} but no longer breaks that rule "
                           "(or is gone): remove it from the list")
    return out


def main(argv: list[str]) -> int:
    path = Path(argv[0]) if argv else registry.DEFAULT
    try:
        entries = registry.load_with_source(path)
        allow = load_allow()
    except (registry.RegistryError, yaml.YAMLError) as e:
        print(f"[mutate] {e}", file=sys.stderr)
        return 2
    bad = problems(entries, allow, whole=path.resolve() == registry.DEFAULT.resolve())
    for b in bad:
        print(f"  {b}")
    n = len(allow["generic"] | allow["shared"])
    print(f"[mutate] fails_with: {len(bad)} problem(s); {n} older entries listed in {ALLOW.name}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
