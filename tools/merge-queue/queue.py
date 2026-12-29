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
Batches: when several approvals wait, a run first tries them all as ONE batch (an approval spec of tags joined by
commas): prepare chains the merges (main + A, then + B, ...: numbered in turn) and makes one merge commit of main and
every member with the last link's tree, the checks run once on it (every check any member needs), and land pushes it
only if all of them passed and every member is still its approved head on an unmoved main. A batch that is not green touches no tag and
logs one row: the same run then takes each approval alone, exactly as without batches, so no check is ever skipped
for a branch and a red member is found and dropped the usual way.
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
import urllib.request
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


def batch_tags(spec: str) -> list[str]:
    """The tags of an approval spec: one tag, or a batch of tags joined by spaces. No ref name can hold a space, so a
    remote tag is never read as a batch (a comma, by contrast, is legal in a ref name)."""
    return spec.split()


def is_tag(tag: str) -> bool:
    try:
        parse_tag(tag)
        return True
    except QueueError:
        return False


def is_batch(spec: str) -> bool:
    """A batch is two or more space-separated pieces that each parse as an approval tag (as select builds it).
    Anything else, any tag holding a comma included, takes the single path: refused as invalid, logged, its tag
    deleted."""
    tags = batch_tags(spec)
    return len(tags) >= 2 and all(is_tag(t) for t in tags)


def members(branch: str, head: str) -> list[tuple[str, str]]:
    """(branch, head) per member from prepare's space-separated lists; refuses lists of different lengths."""
    bs, hs = branch.split(), head.split()
    if len(bs) != len(hs) or not all(bs) or not all(hs):
        raise QueueError(f"branch list {branch!r} and head list {head!r} do not pair up")
    return list(zip(bs, hs))


# ---- the merge commit --------------------------------------------------------------------------------------------

def merge_env(*commits: str) -> dict:
    when = max(int(git("show", "-s", "--format=%ct", c).stdout.strip()) for c in commits)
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


def build_chain(base: str, pairs: list[tuple[str, str]], worktree: bool = True) -> str | None:
    """A batch's merge (one member: build_merge itself). Each member is merged onto the previous merge in order, each
    numbered by renumber.py in turn, but those links never land: the result is ONE merge commit of target + every
    member (parents: base, then each member's head) with the last link's tree. So every commit the target gets is the
    commit the checks ran on; no untested intermediate state reaches it. Its message keeps one `Merge <branch>
    (<sha>) via merge queue` line per member. None if any member conflicts."""
    if len(pairs) == 1:
        branch, head = pairs[0]
        return build_merge(base, head, branch, worktree=worktree)
    cur, notes = base, []
    for branch, head in pairs:
        cur = build_merge(cur, head, branch, worktree=False)
        if cur is None:
            return None
        notes.append(git("show", "-s", "--format=%B", cur).stdout.strip())
    n = CFG["short_sha_len"]
    msg = (f"Merge a batch of {len(pairs)} via merge queue: "
           + ", ".join(f"{b} ({h[:n]})" for b, h in pairs) + "\n\n" + "\n\n".join(notes) + "\n")
    tree = git("rev-parse", f"{cur}^{{tree}}").stdout.strip()
    parents = [x for _, h in pairs for x in ("-p", h)]
    merge = git("commit-tree", tree, "-p", base, *parents, env={**merge_env(base, *[h for _, h in pairs]), **ISOLATED},
                input=msg).stdout.strip()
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


def log_text() -> str:
    """The log file as the remote has it now ("" when there is none yet)."""
    parent = remote_ref(f"refs/heads/{CFG['log_branch']}")
    if not parent:
        return ""
    fetch(parent)
    p = git("show", f"{parent}:{CFG['log_file']}", check=False)
    return p.stdout if p.returncode == 0 else ""


def log_rows(text: str) -> list[tuple[str, str]]:
    """(approval spec, outcome) of every decision row of the log, oldest first."""
    rows = []
    for line in text.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split(" | ")]
        if len(cells) >= 4 and cells[1].startswith("`"):
            rows.append((cells[1].strip("`"), cells[3]))
    return rows


def last_red_batch(text: str, waiting: list[str]) -> list[str]:
    """The approvals still waiting among which the newest red batch hides its red member, in that batch's order; none
    when its red member is already out: one of them went red alone, or left without landing (sent back by triage.py,
    or its branch moved). What landed since is not the red one, so the rest stay under suspicion."""
    rows = log_rows(text)
    at = max((i for i, (spec, outcome) in enumerate(rows) if " " in spec and outcome == "batch-red"), default=None)
    if at is None:
        return []
    batch, since = rows[at][0].split(), rows[at + 1:]
    if any((t, "red") in since or (t not in waiting and (t, "landed") not in since) for t in batch):
        return []
    return [t for t in batch if t in waiting]


def halves(tags: list[str]) -> list[str]:
    """The two halves of a red batch, each one approval spec (a batch, or the one tag it holds)."""
    mid = (len(tags) + 1) // 2
    return [" ".join(h) for h in (tags[:mid], tags[mid:]) if h]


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
    # A re-dispatch after a failed run (triage.py) leaves the red approvals out; their tags are not touched.
    drop = {t.removeprefix("refs/tags/") for t in a.exclude.split()}
    tags = [t for t in tags if t not in drop]
    # Two or more waiting: the batch of all of them first, then each alone (a no-op for a tag the batch landed).
    # --singles (triage could not name a batch's red member): each alone only.
    valid = [t for t in tags if is_tag(t)]  # a junk tag only runs alone (refused as invalid there)
    # The queue heals itself: while the newest red batch still hides its red member, this run takes its first half,
    # then its second, then the others. A red half ends the run (the approval matrix is fail-fast) and is the newest
    # red batch of the next one, which halves it again, down to the one red approval; that one loses its tag alone.
    # An approval left out by --exclude does not wait here: when it is the red member, the rest batch again at once.
    red = [] if a.singles else last_red_batch(log_text(), valid)
    if red:
        print(f"[merge-queue] the last batch was red and {len(red)} of its approvals wait: run by halves",
              file=sys.stderr)
    others = [t for t in valid if t not in red]
    groups = halves(red) + ([" ".join(others)] if len(others) >= 2 else [])
    if not a.singles:
        tags = groups + [t for t in tags if t not in groups]
    out(tags=json.dumps(tags, separators=(",", ":")), count=str(len(tags)))


def prepare_batch(spec: str, root: Path) -> dict:
    """A batch's prepare: its members are the ready approvals that chain cleanly, in spec order (any other approval
    is left to its own run). Fewer than two members: status batch-skip (no checks, no tag touched)."""
    res = {"status": "batch-skip", "reason": "", "branch": "", "base": "", "head": "", "merge": "", "required": ""}
    base, cur, pairs, left = None, None, [], []
    for tag in batch_tags(spec):
        st = approval_state(tag)
        if st["status"] != "ready" or (base is not None and st["base"] != base):
            left.append(f"{tag} ({st['status'] if st['status'] != 'ready' else 'main moved'})")
            continue
        base = st["base"]
        try:
            m = build_merge(cur or base, st["head"], st["branch"], worktree=False)
        except renumber.Refused as e:  # MainHasPlaceholder included: that approval's own run reports it
            m = None
            left.append(f"{tag} (unnumbered: {e})")
        if m is None:
            if not left or not left[-1].startswith(tag):
                left.append(f"{tag} (does not merge onto the batch)")
            continue
        cur = m
        pairs.append((st["branch"], st["head"]))
    note = ("; left to their own runs: " + ", ".join(left)) if left else ""
    if len(pairs) < 2:
        res["reason"] = f"{len(pairs)} member(s) ready, a batch needs two" + note
        return res
    merge = build_chain(base, pairs, worktree=False)  # the one commit build and land rebuild (same code path)
    req = required_checks(base, merge, root)
    res.update(status="ready", reason=f"batch of {len(pairs)}" + note, branch=" ".join(b for b, _ in pairs),
               base=base, head=" ".join(h for _, h in pairs), merge=merge, required=",".join(req))
    res.update({f"check_{c}": "true" for c in req})
    return res


def cmd_prepare(a) -> None:
    if is_batch(a.tag):
        res = prepare_batch(a.tag, Path(a.root))
        for c in all_checks():
            res.setdefault(f"check_{c}", "false")
        out(**res)
        return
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
    pairs = members(a.branch, a.head)
    fetch(a.base, *[h for _, h in pairs])
    merge = build_chain(a.base, pairs, worktree=True)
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


# The commit status a landed merge carries (ci.yml and s4-checks.yml `queued`): a push to main that only looks like the
# queue's (its committer and subject can be copied) has no such status, so its `queued` job fails and main goes red.
TESTED_CONTEXT = "merge-queue/tested"


def mark_tested(sha: str) -> str:
    """Set the TESTED_CONTEXT status on a merge the queue has just pushed. It cannot come earlier: GitHub knows the
    merge only once it is pushed (the checks rebuild it from base and head). Returns "" or why it was not set; never
    raises, because the push has happened and the landing must still be logged (a missing mark turns main red, which
    is the signal). MQ_MARK_DIR (self-test) records marks as files instead of calling GitHub."""
    if os.environ.get("MQ_MARK_DIR"):
        (Path(os.environ["MQ_MARK_DIR"]) / sha).write_text(TESTED_CONTEXT + "\n")
        return ""
    token, repo = os.environ.get("MQ_MARK_TOKEN"), os.environ.get("GITHUB_REPOSITORY")
    if not token or not repo:
        return "tested mark not set: no MQ_MARK_TOKEN or GITHUB_REPOSITORY"
    api = os.environ.get("GITHUB_API_URL", "https://api.github.com")
    body = json.dumps({"state": "success", "context": TESTED_CONTEXT, "target_url": os.environ.get("MQ_RUN_URL", ""),
                       "description": "every required check passed on this merge in the queue"}).encode()
    req = urllib.request.Request(f"{api}/repos/{repo}/statuses/{sha}", data=body, method="POST",
                                 headers={"Authorization": f"Bearer {token}", "Accept": "application/vnd.github+json"})
    try:
        with urllib.request.urlopen(req, timeout=30):
            return ""
    except OSError as e:  # urllib's HTTPError and URLError are OSErrors
        return f"tested mark not set: {e}"


def refuse_without_always_checks(required: list[str]) -> None:
    """Land never pushes a merge whose run did not require every always-check (single or batch)."""
    missing = [c for c in always_checks() if c not in required]
    if missing:
        raise QueueError(f"{', '.join(missing)} not among the required checks: refusing to land")


def land_batch(a) -> None:
    """A batch's land: push the tested chain only if every required check passed, every member is still its approved
    head and main has not moved. Landed: each member's tag is deleted and logged. Anything else keeps every tag (each
    approval then runs alone, as without batches) and logs one row for the batch."""
    attempts = CFG["attempts"]
    if a.status == "batch-skip":
        print(f"[merge-queue] batch skipped: {a.reason}")
        out(outcome="batch-skip")
        return
    pairs = members(a.branch, a.head) if a.status == "ready" else []
    tags = [tag_name(b, h) for b, h in pairs]
    outcome, detail = decide(a.status, [c for c in a.required.split(",") if c], parse_results(a.results))
    if outcome == "green":
        required = [c for c in a.required.split(",") if c]
        refuse_without_always_checks(required)
        for tag in tags:
            now = approval_state(tag)
            if now["status"] != "ready":
                outcome, detail = "batch-stale", f"{tag}: {now['status']}: {now['reason']}"
                break
            if now["base"] != a.base:
                outcome, detail = "main-moved", f"{CFG['target']} moved to {now['base'][:12]} during the checks"
                break
        if outcome == "green":
            merge = build_chain(a.base, pairs, worktree=False)
            if merge != a.merge:
                raise QueueError(f"rebuilt batch merge {merge} is not the tested {a.merge}: refusing to push")
            p = git("push", "--porcelain", REMOTE, f"{merge}:refs/heads/{CFG['target']}", check=False)
            if p.returncode == 0:
                outcome, detail = "landed", f"{CFG['target']} is now {merge[:12]}"
                detail += "".join(f"; {w}" for w in [mark_tested(merge)] if w)
            elif remote_ref(f"refs/heads/{CFG['target']}") != a.base:
                outcome, detail = "main-moved", f"{CFG['target']} moved before the push"
            else:
                raise QueueError(f"push refused: {p.stdout.strip()} {p.stderr.strip()}")
    if a.attempt >= attempts and outcome == "main-moved":
        outcome = "gave-up"
    if outcome == "landed":
        for tag in tags:
            delete_tag(tag)
            log(tag, a.attempt, "landed", f"in a batch of {len(tags)}; {detail}; tag deleted")
    else:
        why = detail or a.reason
        log(a.tag, a.attempt, f"batch-{outcome}" if not outcome.startswith("batch-") else outcome,
            f"{why}; every tag kept" + ("; its halves run next" if outcome == "red" else ""))
    out(outcome=outcome)


def cmd_land(a) -> None:
    if is_batch(a.tag):
        land_batch(a)
        return
    attempts = CFG["attempts"]
    required = [c for c in a.required.split(",") if c]
    outcome, detail = decide(a.status, required, parse_results(a.results))
    if outcome == "green":
        refuse_without_always_checks(required)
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
                detail += "".join(f"; {w}" for w in [mark_tested(merge)] if w)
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
    s = sub.add_parser("select"); s.add_argument("--tag", default="")
    s.add_argument("--exclude", default=""); s.add_argument("--singles", action="store_true")
    s.set_defaults(f=cmd_select)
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
