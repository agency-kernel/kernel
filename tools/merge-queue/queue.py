#!/usr/bin/env python3
"""Merge queue (tools/merge-queue/README.md): lands approved branches on the target branch.

An approval is a tag <prefix><branch>/<short-sha> on the approved commit. For each approval:
  prepare  checks the tag still names the branch head, builds the merge of target + branch (reproducible: fixed
           identity, message and dates) and says which checks the merge needs;
  build    rebuilds that same merge commit in another runner (the checks run on it) and refuses a different hash;
  pr-build (a pull request's own CI run) when the branch carries a placeholder, checks out the merge the queue
           would build from the same two parents (numbered by renumber.py), so the pull request is tested as it
           will land: contracts/vnext merged three ways onto main's newest version, never a stale snapshot;
  land     takes the check results; pushes the tested merge commit to the target only if every required check
           passed, the branch head is still the approved commit and the target has not moved (a plain push, never
           forced: git refuses it if the target moved). Every decision is logged; a stale, conflicting or red
           approval loses its tag.
Values come from config.toml next to this file. Inputs from tags and workflow fields arrive as arguments or
environment variables, never spliced into shell text.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REMOTE = "origin"
sys.path.insert(0, str(HERE))
import renumber  # noqa: E402  (lane P1: placeholders are numbered in the merge itself)


class QueueError(Exception):
    pass


# Plain `key = "string" | integer | true | false` lines and `[[table]]` headers: all config.toml uses. Lets queue.py
# run on Python 3.9 (macOS python3) without tomllib (3.11+) or tomli installed.
_TOML_KV = re.compile(r'^([A-Za-z0-9_-]+)\s*=\s*("(?:[^"\\]|\\.)*"|-?[0-9]+|true|false)\s*(?:#.*)?$')


def loads_toml(text: str) -> dict:
    try:
        import tomllib  # Python 3.11+
        return tomllib.loads(text)
    except ModuleNotFoundError:
        pass
    try:
        import tomli
        return tomli.loads(text)
    except ModuleNotFoundError:
        pass
    root: dict = {}
    cur = root
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        m = re.fullmatch(r"\[\[([A-Za-z0-9_-]+)\]\]\s*(?:#.*)?", line)
        if m:
            cur = {}
            root.setdefault(m.group(1), []).append(cur)
            continue
        m = _TOML_KV.match(line)
        if not m:
            raise QueueError(f"config line {n}: {line!r} needs a full TOML reader (Python 3.11+, or pip install tomli)")
        v = m.group(2)
        cur[m.group(1)] = json.loads(v) if v[0] == '"' or v in ("true", "false") else int(v)
    return root


def load_config() -> dict:
    return loads_toml(Path(os.environ.get("MQ_CONFIG", HERE / "config.toml")).read_text())


CFG = load_config()


# Merge commits are built without the machine's git config (see build_merge).
ISOLATED = {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}


def git(*args: str, check: bool = True, env: dict | None = None, input: str | None = None) -> subprocess.CompletedProcess:
    p = subprocess.run(["git", *args], capture_output=True, text=True, env={**os.environ, **(env or {})}, input=input)
    if check and p.returncode != 0:
        raise QueueError(f"git {' '.join(args)} failed ({p.returncode}): {p.stderr.strip()}")
    return p


def out(**kv: str) -> None:
    """Step outputs: to $GITHUB_OUTPUT when set, always to stdout."""
    lines = [f"{k}={v}" for k, v in kv.items()]
    for line in lines:
        assert "\n" not in line, line
        print(line)
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a") as f:
            f.write("\n".join(lines) + "\n")


# ---- approvals ---------------------------------------------------------------------------------------------------

def valid_branch(branch: str) -> bool:
    return (
        bool(branch)
        and branch != CFG["target"]
        and re.fullmatch(r"[A-Za-z0-9._/-]+", branch) is not None
        and git("check-ref-format", f"refs/heads/{branch}", check=False).returncode == 0
    )


def parse_tag(tag: str) -> tuple[str, str]:
    """approved/<branch>/<short> -> (branch, short). Raises on anything else."""
    tag = tag.removeprefix("refs/tags/")
    prefix, n = CFG["tag_prefix"], CFG["short_sha_len"]
    if not tag.startswith(prefix):
        raise QueueError(f"{tag!r} does not start with {prefix!r}")
    branch, _, short = tag[len(prefix):].rpartition("/")
    if not re.fullmatch(rf"[0-9a-f]{{{n}}}", short):
        raise QueueError(f"{tag!r}: the last part must be {n} lowercase hex digits")
    if not valid_branch(branch):
        raise QueueError(f"{tag!r}: {branch!r} is not a branch name the queue accepts")
    return branch, short


def tag_name(branch: str, sha: str) -> str:
    return f"{CFG['tag_prefix']}{branch}/{sha[: CFG['short_sha_len']]}"


def remote_ref(ref: str) -> str | None:
    p = git("ls-remote", "--exit-code", REMOTE, ref, ref + "^{}", check=False)  # ^{}: an annotated tag's commit
    if p.returncode == 2:
        return None
    if p.returncode != 0:
        raise QueueError(f"ls-remote {ref}: {p.stderr.strip()}")
    rows = [l.split("\t") for l in p.stdout.splitlines()]
    exact = [sha for sha, name in rows if name == ref]
    peeled = [sha for sha, name in rows if name == ref + "^{}"]
    return (peeled or exact or [None])[0]


def fetch(*refspecs: str) -> None:
    git("fetch", "--quiet", "--no-tags", REMOTE, *refspecs)


def delete_tag(tag: str) -> None:
    git("push", "--quiet", REMOTE, f":refs/tags/{tag}", check=False)


def approval_state(tag: str) -> dict:
    """Where the approval stands now. status: ready | stale | merged | gone | invalid (+ reason)."""
    try:
        branch, short = parse_tag(tag)
    except QueueError as e:
        return {"status": "invalid", "reason": str(e), "branch": ""}
    st = {"branch": branch, "short": short}
    approved = remote_ref(f"refs/tags/{tag}")
    if approved is None:
        return {**st, "status": "gone", "reason": "the approval tag is no longer on the remote"}
    if not approved.startswith(short):
        return {**st, "status": "invalid", "reason": f"the tag points at {approved[:12]}, not at {short}"}
    head = remote_ref(f"refs/heads/{branch}")
    if head is None:
        return {**st, "status": "stale", "reason": f"branch {branch} no longer exists"}
    if head != approved:
        return {**st, "status": "stale", "head": head,
                "reason": f"{branch} moved to {head[:12]} after the approval of {short}: a new approval is needed"}
    base = remote_ref(f"refs/heads/{CFG['target']}")
    if base is None:
        raise QueueError(f"target {CFG['target']} not found on {REMOTE}")
    fetch(head, base)
    if git("merge-base", "--is-ancestor", head, base, check=False).returncode == 0:
        return {**st, "status": "merged", "head": head, "base": base,
                "reason": f"{short} is already in {CFG['target']}"}
    return {**st, "status": "ready", "head": head, "base": base, "reason": ""}


# ---- the merge commit --------------------------------------------------------------------------------------------

def merge_env(base: str, head: str) -> dict:
    when = max(int(git("show", "-s", "--format=%ct", c).stdout.strip()) for c in (base, head))
    stamp = f"@{when} +0000"
    return {
        "GIT_AUTHOR_NAME": CFG["committer_name"], "GIT_AUTHOR_EMAIL": CFG["committer_email"],
        "GIT_COMMITTER_NAME": CFG["committer_name"], "GIT_COMMITTER_EMAIL": CFG["committer_email"],
        "GIT_AUTHOR_DATE": stamp, "GIT_COMMITTER_DATE": stamp,
    }


def build_merge(base: str, head: str, branch: str, worktree: bool = True) -> str | None:
    """The merge of target (base) and branch (head) as a commit; None on a conflict. One code path everywhere and
    no machine config (a global commit.gpgsign or merge setting would change the hash): the same inputs give the
    same hash on any runner. The branch's placeholders (a `NEXT_<slug>.sql` migration, `contracts/vnext/`) are
    numbered in the merge's own tree (renumber.py; renumber.Refused when they cannot be), so the commit the checks
    test is the numbered one that lands. With worktree=True the working tree is then checked out on it (for the
    checks)."""
    msg = f"Merge {branch} ({head[: CFG['short_sha_len']]}) via merge queue\n"
    env = {**merge_env(base, head), **ISOLATED}
    p = git("merge-tree", "--write-tree", "--no-messages", base, head, check=False, env=ISOLATED)
    if p.returncode == 1:
        return None
    if p.returncode != 0:
        raise QueueError(f"merge-tree: {p.stderr.strip()}")
    tree, numbered = renumber.renumber(p.stdout.split()[0], base, head)
    if numbered:
        msg += "\nNumbered by the merge queue: " + "; ".join(numbered) + "\n"
    merge = git("commit-tree", tree, "-p", base, "-p", head, env=env, input=msg).stdout.strip()
    if worktree:
        git("checkout", "--quiet", "--detach", merge)
    return merge


# ---- which checks the merge needs --------------------------------------------------------------------------------

def glob_re(pattern: str) -> re.Pattern:
    """A GitHub Actions path filter pattern as a regex: `**` crosses folders, `*` and `?` do not."""
    i, rx = 0, ""
    while i < len(pattern):
        if pattern.startswith("**/", i):
            rx += r"(?:.*/)?"; i += 3
        elif pattern.startswith("**", i):
            rx += r".*"; i += 2
        elif pattern[i] == "*":
            rx += r"[^/]*"; i += 1
        elif pattern[i] == "?":
            rx += r"[^/]"; i += 1
        else:
            rx += re.escape(pattern[i]); i += 1
    return re.compile(rf"\A{rx}\Z")


def push_paths(workflow: Path) -> list[str]:
    import yaml  # PyYAML: on the runner image, as for scripts/mutate.sh

    doc = yaml.safe_load(workflow.read_text())
    on = doc.get("on", doc.get(True))  # YAML 1.1 reads a bare `on` key as true
    paths = (on or {}).get("push", {}).get("paths")
    if not paths:
        raise QueueError(f"{workflow}: no on.push.paths to decide when it runs")
    return paths


def matches(paths: list[str], files: list[str]) -> bool:
    """GitHub semantics: a file counts if the last pattern that matches it is not a `!` pattern."""
    for f in files:
        hit = False
        for p in paths:
            neg = p.startswith("!")
            if glob_re(p[1:] if neg else p).match(f):
                hit = not neg
        if hit:
            return True
    return False


def always_checks() -> list[str]:
    return [c["name"] for c in CFG["always_checks"]]


def all_checks() -> list[str]:
    return always_checks() + [c["name"] for c in CFG["path_checks"]]


def required_checks(base: str, merge: str, root: Path) -> list[str]:
    files = git("diff", "--name-only", base, merge).stdout.split()
    req = always_checks()
    for pc in CFG["path_checks"]:
        if matches(push_paths(root / pc["workflow"]), files):
            req.append(pc["name"])
    return req


# ---- the log -----------------------------------------------------------------------------------------------------

LOG_HEADER = (
    "# Merge queue log\n\nOne row per decision of `.github/workflows/merge-queue.yml` (tools/merge-queue/README.md). "
    "Written by the queue on this branch only.\n\n| When (UTC) | Approval | Attempt | Outcome | Detail | Run |\n"
    "|---|---|---|---|---|---|\n"
)


def log(tag: str, attempt: int, outcome: str, detail: str) -> None:
    now = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%d %H:%M")
    run = os.environ.get("MQ_RUN_URL", "")
    cell = lambda s: str(s).replace("|", "\\|").replace("\n", " ")
    row = f"| {now} | `{cell(tag)}` | {attempt} | {outcome} | {cell(detail)} | {run} |\n"
    print(f"[merge-queue] {tag}: {outcome}: {detail}")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
            f.write(f"**{outcome}** `{tag}` (attempt {attempt}): {detail}\n\n")
    if os.environ.get("MQ_NO_LOG_BRANCH"):
        return
    branch, path = CFG["log_branch"], CFG["log_file"]
    for _ in range(3):  # another writer may push in between (only the queue writes this branch)
        parent = remote_ref(f"refs/heads/{branch}")
        old = ""
        if parent:
            fetch(parent)
            p = git("show", f"{parent}:{path}", check=False)
            old = p.stdout if p.returncode == 0 else ""
        blob = git("hash-object", "-w", "--stdin", input=(old or LOG_HEADER) + row).stdout.strip()
        with tempfile.TemporaryDirectory() as d:
            env = {"GIT_INDEX_FILE": str(Path(d) / "index")}
            if parent:
                git("read-tree", parent, env=env)
            git("update-index", "--add", "--cacheinfo", f"100644,{blob},{path}", env=env)
            tree = git("write-tree", env=env).stdout.strip()
        commit = git("commit-tree", tree, *(["-p", parent] if parent else []), "-m", f"merge queue: {outcome} {tag}",
                     env={**merge_env_now(), **ISOLATED}).stdout.strip()
        if git("push", "--quiet", REMOTE, f"{commit}:refs/heads/{branch}", check=False).returncode == 0:
            return
    print(f"[merge-queue] warning: could not write {path} on {branch}; the run summary has the row", file=sys.stderr)


def merge_env_now() -> dict:
    return {"GIT_AUTHOR_NAME": CFG["committer_name"], "GIT_AUTHOR_EMAIL": CFG["committer_email"],
            "GIT_COMMITTER_NAME": CFG["committer_name"], "GIT_COMMITTER_EMAIL": CFG["committer_email"]}


# ---- commands ----------------------------------------------------------------------------------------------------

def cmd_config(a) -> None:
    print(CFG[a.key])


def cmd_approve(a) -> None:
    if not valid_branch(a.branch):
        raise QueueError(f"{a.branch!r} is not a branch name the queue accepts")
    head = remote_ref(f"refs/heads/{a.branch}")
    if head is None:
        raise QueueError(f"branch {a.branch} is not on {REMOTE}")
    fetch(head)
    tag = tag_name(a.branch, head)
    git("tag", "-a", "-f", tag, head, "-m", f"approved {a.branch} at {head}")
    git("push", "--quiet", REMOTE, f"refs/tags/{tag}")
    print(tag)


def cmd_select(a) -> None:
    """Approvals to process: every approval tag on the remote, oldest first; a pushed tag goes first.

    A push run never takes only its own tag: GitHub keeps one pending run per concurrency group, so approvals pushed
    close together cancel each other's runs, and a tag whose run was cancelled would wait for the schedule. Taking
    every waiting tag makes the next run land it. A tag already landed is gone by then; prepare skips stale ones.
    """
    prefix = CFG["tag_prefix"]
    git("fetch", "--quiet", "--prune", "--prune-tags", "--force", REMOTE,
        f"+refs/tags/{prefix}*:refs/tags/{prefix}*")
    tags = git("for-each-ref", "--sort=creatordate", "--format=%(refname:strip=2)",
               f"refs/tags/{prefix}").stdout.split()
    if a.tag:
        own = a.tag.removeprefix("refs/tags/")
        tags = [own] + [t for t in tags if t != own]
    out(tags=json.dumps(tags, separators=(",", ":")), count=str(len(tags)))


def cmd_prepare(a) -> None:
    st = approval_state(a.tag)
    res = {"status": st["status"], "reason": st.get("reason", ""), "branch": st.get("branch", ""),
           "base": st.get("base", ""), "head": st.get("head", ""), "merge": "", "required": ""}
    if st["status"] == "ready":
        try:
            merge = build_merge(st["base"], st["head"], st["branch"], worktree=False)
        except renumber.MainHasPlaceholder as e:
            merge = False
            res.update(status="main-placeholder", reason=str(e))
        except renumber.Refused as e:
            merge = False
            res.update(status="unnumbered", reason=f"{st['branch']}: {e}")
        if merge is False:
            pass
        elif merge is None:
            res.update(status="conflict", reason=f"{st['branch']} does not merge cleanly into {CFG['target']}")
        else:
            req = required_checks(st["base"], merge, Path(a.root))
            res.update(merge=merge, required=",".join(req))
            res.update({f"check_{c}": "true" for c in req})
    for c in all_checks():
        res.setdefault(f"check_{c}", "false")
    out(**res)


def cmd_build(a) -> None:
    fetch(a.base, a.head)
    merge = build_merge(a.base, a.head, a.branch, worktree=True)
    if merge is None:
        raise QueueError("the merge conflicts here although prepare built it")
    if a.expect and merge != a.expect:
        raise QueueError(f"merge commit {merge} differs from the one prepare built ({a.expect}): refusing to test it")
    print(merge)


def cmd_pr_build(a) -> None:
    """A pull request's own CI run checks out GitHub's merge ref (first parent main, second the branch head). When
    the branch adds a placeholder (a NEXT_ migration, contracts/vnext), check out the queue's numbered merge of the
    same parents instead: the contract tests then compare with main's newest version merged three ways with the
    branch's change, as at landing, and a branch the queue would refuse (`unnumbered`) fails here, before any review
    or approval. Without a placeholder the checkout is left exactly as it is."""
    if git("rev-parse", "--is-shallow-repository").stdout.strip() == "true":
        # The 3-way merge needs the branch's fork point; the whole history is a few MiB.
        ref = os.environ.get("GITHUB_REF", "")
        git("fetch", "--quiet", "--no-tags", "--unshallow", REMOTE, *([ref] if ref.startswith("refs/pull/") else []))
    parents = git("rev-list", "--parents", "-n", "1", "HEAD").stdout.split()[1:]
    if len(parents) != 2:
        raise QueueError(f"pr-build: HEAD is not a pull request's merge ref ({len(parents)} parent(s))")
    found = renumber.placeholders(renumber.Tree(git("rev-parse", "HEAD^{tree}").stdout.strip()))
    if not found:
        print("[merge-queue] pr-build: no placeholder; the pull request's merge is tested as it is")
        return
    base, head = parents
    merge = build_merge(base, head, a.branch, worktree=True)
    if merge is None:
        raise QueueError("pr-build: the branch does not merge cleanly into main")
    print(f"[merge-queue] pr-build: {len(found)} placeholder file(s); testing the queue's numbered merge {merge}")
    print(git("log", "-1", "--format=%B", merge).stdout.strip())


def parse_results(s: str) -> dict:
    res = {}
    for part in filter(None, s.split(",")):
        k, _, v = part.partition("=")
        res[k.strip()] = v.strip()
    return res


def decide(status: str, required: list[str], results: dict) -> tuple[str, str]:
    """(outcome, detail) before touching the remote. Only `success` counts as green: a skipped or cancelled
    required check is not a pass."""
    if status != "ready":
        return status, ""
    red = [c for c in required if results.get(c) == "failure"]
    if red:
        return "red", "failed: " + ", ".join(red)
    missing = [f"{c}={results.get(c, 'absent')}" for c in required if results.get(c) != "success"]
    if missing:
        return "incomplete", "not passed: " + ", ".join(missing)
    return "green", ""


def cmd_land(a) -> None:
    attempts = CFG["attempts"]
    required = [c for c in a.required.split(",") if c]
    outcome, detail = decide(a.status, required, parse_results(a.results))
    if outcome == "green":
        missing = [c for c in always_checks() if c not in required]
        if missing:
            raise QueueError(f"{', '.join(missing)} not among the required checks: refusing to land")
        now = approval_state(a.tag)  # again: the branch may have moved, or the tag gone, during the checks
        if now["status"] != "ready":
            outcome, detail = now["status"], now["reason"]
        elif now["base"] != a.base:
            outcome, detail = "main-moved", f"{CFG['target']} moved to {now['base'][:12]} during the checks"
        else:
            merge = build_merge(a.base, a.head, a.branch, worktree=False)
            if merge != a.merge:
                raise QueueError(f"rebuilt merge {merge} is not the tested {a.merge}: refusing to push")
            p = git("push", "--porcelain", REMOTE, f"{merge}:refs/heads/{CFG['target']}", check=False)
            if p.returncode == 0:
                outcome, detail = "landed", f"{CFG['target']} is now {merge[:12]}"
            elif remote_ref(f"refs/heads/{CFG['target']}") != a.base:
                outcome, detail = "main-moved", f"{CFG['target']} moved before the push"
            else:
                raise QueueError(f"push refused: {p.stdout.strip()} {p.stderr.strip()}")
    if outcome == "main-moved" and a.attempt >= attempts:
        outcome, detail = "gave-up", f"{detail}; {attempts} attempts used, the tag stays for the next run"
    keep_tag = outcome in ("main-moved", "gave-up", "incomplete", "gone", "main-placeholder")
    if not keep_tag:
        delete_tag(a.tag)
    if outcome != "gone":
        why = detail or a.reason
        log(a.tag, a.attempt, outcome, why + ("" if keep_tag else "; tag deleted"))
    out(outcome=outcome)


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("config"); s.add_argument("key"); s.set_defaults(f=cmd_config)
    s = sub.add_parser("approve"); s.add_argument("branch"); s.set_defaults(f=cmd_approve)
    s = sub.add_parser("select"); s.add_argument("--tag", default=""); s.set_defaults(f=cmd_select)
    s = sub.add_parser("prepare"); s.add_argument("--tag", required=True); s.add_argument("--root", default=".")
    s.set_defaults(f=cmd_prepare)
    s = sub.add_parser("build")
    for k in ("base", "head", "branch"):
        s.add_argument(f"--{k}", required=True)
    s.add_argument("--expect", default=""); s.set_defaults(f=cmd_build)
    s = sub.add_parser("pr-build"); s.add_argument("--branch", required=True); s.set_defaults(f=cmd_pr_build)
    s = sub.add_parser("land")
    for k in ("tag", "status"):
        s.add_argument(f"--{k}", required=True)
    for k in ("base", "head", "merge", "branch", "required", "results", "reason"):
        s.add_argument(f"--{k}", default="")
    s.add_argument("--attempt", type=int, default=1); s.set_defaults(f=cmd_land)
    a = ap.parse_args(argv)
    try:
        a.f(a)
    except (QueueError, renumber.Refused) as e:
        print(f"[merge-queue] error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
