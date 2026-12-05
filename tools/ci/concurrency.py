"""Concurrency groups of the workflows (docs/runner.md, "Main runs"), checked by tools/ci/selftest.py.

GitHub evaluates `concurrency.group` and `cancel-in-progress` per run. This module evaluates them with a small
interpreter of the expression subset the workflows use (contexts, string literals, ==, !=, !, &&, ||, format(),
startsWith(), contains() on strings), so
the self-test checks what a run would actually get, not the text:

- a push to main: one group per workflow, without the commit sha or run id, never cancelled. GitHub then lets the
  running main check finish and keeps only the newest pending one (older pending runs in the group are replaced);
- a pull request: one group per pull request, cancelled by a newer push (only workflows that run on a new push to a
  pull request, `synchronize`; one that runs only when it closes has nothing to replace);
- a merge-queue run (workflow_call with input `merge_sha`): one group per merge commit, never cancelled.
"""
from __future__ import annotations

import re

TOKEN = re.compile(r"\s*(?:(?P<str>'(?:[^']|'')*')|(?P<op>&&|\|\||==|!=|!|\(|\)|,)|(?P<num>\d+)|(?P<id>[A-Za-z_][\w.-]*))")


def _tokens(expr: str) -> list[tuple[str, str]]:
    out, i = [], 0
    while i < len(expr):
        if expr[i:].strip() == "":
            break
        m = TOKEN.match(expr, i)
        if not m:
            raise ValueError(f"cannot parse expression at {expr[i:]!r}")
        kind = m.lastgroup
        out.append((kind, m.group(kind)))
        i = m.end()
    return out


def _lookup(ctx: dict, path: str):
    if path in ("true", "false", "null"):
        return {"true": True, "false": False, "null": None}[path]
    cur = ctx
    for part in path.split("."):
        if not isinstance(cur, dict) or part not in cur:
            return None
        cur = cur[part]
    return cur


def _truthy(v) -> bool:
    return v not in (None, False, "", 0)


def _str(v) -> str:
    return "" if v is None else ("true" if v is True else "false" if v is False else str(v))


class _Parser:
    def __init__(self, expr: str, ctx: dict):
        self.t, self.i, self.ctx = _tokens(expr), 0, ctx

    def peek(self):
        return self.t[self.i] if self.i < len(self.t) else ("end", "")

    def take(self, want: str | None = None):
        tok = self.peek()
        if want is not None and tok[1] != want:
            raise ValueError(f"expected {want!r}, got {tok[1]!r}")
        self.i += 1
        return tok

    def parse(self):
        v = self.or_()
        if self.peek()[0] != "end":
            raise ValueError(f"trailing {self.peek()[1]!r}")
        return v

    def or_(self):
        v = self.and_()
        while self.peek()[1] == "||":
            self.take()
            r = self.and_()
            v = v if _truthy(v) else r
        return v

    def and_(self):
        v = self.eq()
        while self.peek()[1] == "&&":
            self.take()
            r = self.eq()
            v = r if _truthy(v) else v
        return v

    def eq(self):
        v = self.unary()
        while self.peek()[1] in ("==", "!="):
            op = self.take()[1]
            r = self.unary()
            same = _str(v).lower() == _str(r).lower() if isinstance(v, str) or isinstance(r, str) else v == r
            v = same if op == "==" else not same
        return v

    def unary(self):
        if self.peek()[1] == "!":
            self.take()
            return not _truthy(self.unary())
        return self.atom()

    def atom(self):
        kind, text = self.take()
        if kind == "str":
            return text[1:-1].replace("''", "'")
        if kind == "num":
            return int(text)
        if text == "(":
            v = self.or_()
            self.take(")")
            return v
        if kind == "id" and self.peek()[1] == "(":
            self.take("(")
            args = []
            while self.peek()[1] != ")":
                args.append(self.or_())
                if self.peek()[1] == ",":
                    self.take()
            self.take(")")
            if text == "startsWith":
                return _str(args[0]).lower().startswith(_str(args[1]).lower())
            if text == "contains":
                return _str(args[1]).lower() in _str(args[0]).lower()
            if text != "format":
                raise ValueError(f"function {text}() is not supported")
            return re.sub(r"\{(\d+)\}", lambda m: _str(args[int(m.group(1)) + 1]), _str(args[0]))
        if kind == "id":
            return _lookup(self.ctx, text)
        raise ValueError(f"unexpected {text!r}")


def evaluate(value, ctx: dict):
    """A workflow value: a plain YAML scalar, one `${{ }}` expression (its value), or text with embedded ones."""
    if not isinstance(value, str):
        return value
    parts = re.split(r"\$\{\{(.*?)\}\}", value)
    if len(parts) == 3 and parts[0].strip() == "" and parts[2].strip() == "":
        return _Parser(parts[1], ctx).parse()
    return "".join(p if i % 2 == 0 else _str(_Parser(p, ctx).parse()) for i, p in enumerate(parts))


def _on(doc: dict) -> dict:
    on = doc.get("on", doc.get(True)) or {}
    return {k: {} for k in on} if isinstance(on, list) else {k: (v or {}) for k, v in on.items()}


def _run(event: str, ref: str, sha: str, run_id: str, inputs: dict | None = None) -> dict:
    return {"github": {"event_name": event, "ref": ref, "sha": sha, "run_id": run_id}, "inputs": inputs or {}}


# Pull request activity types GitHub uses when `types` is not given.
PR_DEFAULT_TYPES = ["opened", "synchronize", "reopened"]


def _pushes_to_pr(on: dict) -> bool:
    """Runs again on a new push to a pull request (`synchronize`), so an older run can be replaced."""
    if "pull_request" not in on:
        return False
    return "synchronize" in ((on["pull_request"] or {}).get("types") or PR_DEFAULT_TYPES)


def problems(workflows: dict[str, dict]) -> list[str]:
    bad = []
    for wf, doc in sorted(workflows.items()):
        on = _on(doc)
        pr = _pushes_to_pr(on)
        conc = doc.get("concurrency")
        if conc is None:
            if pr:
                bad.append(f"{wf}: pull_request runs but no concurrency group (a newer push would not cancel)")
            continue
        if isinstance(conc, str):
            conc = {"group": conc, "cancel-in-progress": False}

        def run(ctx):
            return _str(evaluate(conc.get("group"), ctx)), _truthy(evaluate(conc.get("cancel-in-progress", False), ctx))

        groups = {}
        if "main" in ((on.get("push") or {}).get("branches") or []):
            (g1, c1), (g2, c2) = run(_run("push", "refs/heads/main", "a" * 40, "111")), run(_run("push", "refs/heads/main", "b" * 40, "222"))
            if g1 != g2 or "a" * 40 in g1 or "111" in g1:
                bad.append(f"{wf}: a push to main gets a group per commit or run ({g1!r}, {g2!r}): pending main runs pile up")
            if c1 or c2:
                bad.append(f"{wf}: a push to main cancels the running main check")
            groups["main"] = g1
        if pr:
            (g1, c1), (g2, _) = run(_run("pull_request", "refs/pull/7/merge", "a" * 40, "111")), run(_run("pull_request", "refs/pull/7/merge", "b" * 40, "222"))
            g3, _ = run(_run("pull_request", "refs/pull/8/merge", "c" * 40, "333"))
            if g1 != g2 or g1 == g3:
                bad.append(f"{wf}: pull request runs are not one group per pull request ({g1!r}, {g2!r}, {g3!r})")
            if not c1:
                bad.append(f"{wf}: a newer push to a pull request does not cancel its older run")
            groups["pr"] = g1
        if "merge_sha" in ((on.get("workflow_call") or {}).get("inputs") or {}):
            ctx = lambda m: _run("push", "refs/tags/approved/x", "d" * 40, "444", {"merge_sha": m, "base": "b", "head": "h", "branch": "x"})
            (g1, c1), (g2, _) = run(ctx("e" * 40)), run(ctx("f" * 40))
            if g1 == g2 or "e" * 40 not in g1:
                bad.append(f"{wf}: merge-queue runs are not one group per merge commit ({g1!r}, {g2!r})")
            if c1:
                bad.append(f"{wf}: a merge-queue run can be cancelled")
            groups["mq"] = g1
        if "merge_group" in on or "merge_sha" in ((on.get("workflow_call") or {}).get("inputs") or {}):
            # GitHub's native queue: the workflow runs on a merge group commit (its own trigger, or called by
            # native-queue.yml with no inputs). One group per group commit, never cancelled (README "Native queue").
            mg = "refs/heads/gh-readonly-queue/main/pr-7-" + "0" * 40
            (g1, c1), (g2, _) = run(_run("merge_group", mg, "1" * 40, "555")), run(_run("merge_group", mg, "2" * 40, "666"))
            if g1 == g2 or "1" * 40 not in g1:
                bad.append(f"{wf}: merge group runs are not one group per group commit ({g1!r}, {g2!r})")
            if c1:
                bad.append(f"{wf}: a merge group run can be cancelled")
            groups["merge_group"] = g1
        if len(set(groups.values())) != len(groups):
            bad.append(f"{wf}: main, pull request and merge-queue runs share a group ({groups})")
    return bad
