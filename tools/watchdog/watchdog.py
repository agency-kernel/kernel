#!/usr/bin/env python3
"""Flow watchdog (tools/watchdog/README.md, ADR 028 step 6): a plain script, not a model. It reads GitHub's REST API
(curl, the workflow's GITHUB_TOKEN) and keeps ONE issue labelled `label` (config.toml) up to date, listing what
breaks the flow rules of AGENTS.md:

- open pull requests older than `pr_max_age_hours`;
- pull requests whose base is not the target (stacked);
- pull request branches more than `max_behind_commits` behind the target;
- more than `max_open_prs` open non-draft pull requests;
- approval tags older than `tag_max_age_hours` (stuck in the queue);
- target commits not made by the queue since the last run (the merge button or a direct push), kept listed for
  `bypass_keep_hours`;
- main is red: the newest decided run (`red_conclusions` or success; a cancelled or skipped run decides nothing) of a
  workflow that runs on push to the target failed. One line per such workflow at the top of the issue, and the issue
  carries `main_red_label` until every one is green again.

The issue is opened when something is listed, edited while it stays, closed when everything is clear and reopened
when something comes back. Its body ends with a hidden state block (the target head seen last, the bypasses still
listed), so "since the last run" needs no other storage.

Usage: watchdog.py [--dry-run]   env: GITHUB_TOKEN, GITHUB_REPOSITORY, GITHUB_API_URL, WATCHDOG_RUN_URL (optional)
"""
from __future__ import annotations

import argparse
import datetime as dt
import itertools
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
import urllib.parse
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
STATE_RE = re.compile(r"<!-- flow-watchdog-state (\{.*?\}) -->", re.S)
# The committer of a commit made with GitHub's merge (or squash, or rebase) button.
WEB_FLOW_EMAIL = "noreply@github.com"


def load_config(path: Path = HERE / "config.toml", queue_path: Path = ROOT / "tools/merge-queue/config.toml") -> dict:
    with open(path, "rb") as f:
        cfg = tomllib.load(f)
    with open(queue_path, "rb") as f:
        q = tomllib.load(f)
    cfg["queue"] = {k: q[k] for k in ("target", "tag_prefix", "committer_name", "committer_email")}
    return cfg


# ---- GitHub REST through curl ------------------------------------------------------------------------------------

class ApiError(RuntimeError):
    pass


class GitHub:
    """Minimal REST client. curl reads the token from stdin (`--config -`), so it never shows in a process list."""

    def __init__(self, api: str, repo: str, token: str):
        if not re.fullmatch(r"[\w.-]+/[\w.-]+", repo):
            raise ApiError(f"bad repository name {repo!r}")
        if not token or re.search(r'["\\\s]', token):
            raise ApiError("GITHUB_TOKEN is missing or malformed")
        self.base, self.token = f"{api.rstrip('/')}/repos/{repo}", token

    def call(self, method: str, path: str, params: dict | None = None, body: dict | None = None,
             allow: tuple[int, ...] = ()):
        url = self.base + path + ("?" + urllib.parse.urlencode(params) if params else "")
        cmd = ["curl", "-sS", "--config", "-", "-X", method, "-H", "Accept: application/vnd.github+json",
               "-H", "X-GitHub-Api-Version: 2022-11-28", "-w", "\n%{http_code}", "--max-time", "60"]
        if method == "GET":
            cmd += ["--retry", "3"]  # a write is not retried: a lost answer must not open a second issue
        with tempfile.NamedTemporaryFile("w", suffix=".json") as data:
            if body is not None:
                json.dump(body, data)
                data.flush()
                cmd += ["-H", "Content-Type: application/json", "--data-binary", f"@{data.name}"]
            p = subprocess.run(cmd + [url], input=f'header = "Authorization: Bearer {self.token}"\n',
                               capture_output=True, text=True)
        if p.returncode != 0:
            raise ApiError(f"{method} {path}: curl exit {p.returncode}: {p.stderr.strip()[:300]}")
        text, _, code = p.stdout.rpartition("\n")
        status = int(code)
        if status in allow:
            return None
        if status >= 300:
            raise ApiError(f"{method} {path}: HTTP {status}: {text[:300]}")
        return json.loads(text) if text.strip() else None

    def get(self, path: str, **params):
        return self.call("GET", path, params or None)

    def get_all(self, path: str, max_pages: int = 10, **params) -> list:
        out = []
        for page in range(1, max_pages + 1):
            got = self.call("GET", path, {**params, "per_page": 100, "page": page})
            out += got
            if len(got) < 100:
                return out
        raise ApiError(f"GET {path}: more than {max_pages} pages")


# ---- what is listed ----------------------------------------------------------------------------------------------

def parse_time(s: str) -> dt.datetime:
    return dt.datetime.fromisoformat(s.replace("Z", "+00:00"))


def hours(now: dt.datetime, s: str) -> float:
    return (now - parse_time(s)).total_seconds() / 3600


def age(h: float) -> str:
    return f"{int(h * 60)} min" if h < 1 else f"{h:.1f} h"


def clean(text: str) -> str:
    """Text from GitHub (titles, branch names) made safe for the issue: one line, no HTML (it could end the hidden
    state comment) and no @mention that would notify someone."""
    text = " ".join(str(text).split())
    return text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("@", "@\u200b")[:200]


def pr_row(pr: dict, extra: str) -> str:
    draft = " (draft)" if pr.get("draft") else ""
    return f"#{pr['number']} {clean(pr['title'])}{draft}, branch `{clean(pr['head']['ref'])}`: {extra}"


def check_prs(gh, cfg: dict, now: dt.datetime) -> dict[str, list[str]]:
    target = cfg["queue"]["target"]
    prs = sorted(gh.get_all("/pulls", state="open"), key=lambda p: p["number"])
    old = [pr_row(p, f"open {age(hours(now, p['created_at']))}") for p in prs
           if hours(now, p["created_at"]) > cfg["pr_max_age_hours"]]
    stacked = [pr_row(p, f"base is `{clean(p['base']['ref'])}`, not `{target}`") for p in prs
               if p["base"]["ref"] != target]
    behind = []
    for p in prs:
        cmp = gh.get(f"/compare/{urllib.parse.quote(target, safe='')}...{p['head']['sha']}", per_page=1)
        if cmp["behind_by"] > cfg["max_behind_commits"]:
            behind.append(pr_row(p, f"{cmp['behind_by']} commits behind `{target}`: merge `{target}` in"))
    ready = [p for p in prs if not p.get("draft")]
    many = ([pr_row(p, "not a draft") for p in ready] if len(ready) > cfg["max_open_prs"] else [])
    return {"old": old, "stacked": stacked, "behind": behind, "many": many}


def check_tags(gh, cfg: dict, now: dt.datetime) -> list[str]:
    prefix = cfg["queue"]["tag_prefix"]
    rows = []
    for ref in gh.get_all(f"/git/matching-refs/tags/{prefix}"):
        name = ref["ref"].removeprefix("refs/tags/")
        obj = ref["object"]
        if obj["type"] == "tag":  # annotated (approve.sh makes these): the tagger's date is the approval time
            when = gh.get(f"/git/tags/{obj['sha']}")["tagger"]["date"]
        else:
            when = gh.get(f"/commits/{obj['sha']}")["commit"]["committer"]["date"]
        h = hours(now, when)
        if h > cfg["tag_max_age_hours"]:
            rows.append(f"`{clean(name)}`, approved {age(h)} ago: run merge-queue.yml by hand (workflow_dispatch) "
                        "or read its last run's summary")
    return sorted(rows)


def by_queue(commit: dict, cfg: dict) -> bool:
    """A commit the queue made: its fixed identity, its parents (target + branch, or target + one per member for "Merge
    a batch of N", queue.py build_batch) and its subject ("Merge ... via merge queue", one merge or a batch). The same definition as the `queued` gate of ci.yml and s4-checks.yml, which
    also requires the queue's merge-queue/tested status, so a copy of all of this still turns main red. This makes a
    bypass visible; it does not prevent one (ADR 028, "Known gap")."""
    c = commit["commit"]["committer"]
    q = cfg["queue"]
    msg = commit["commit"].get("message", "").lower()
    batch = re.match(r"merge a batch of (\d+) via merge queue:", msg)
    want = int(batch.group(1)) + 1 if batch else 2
    return (c["name"] == q["committer_name"] and c["email"] == q["committer_email"] and want >= 2
            and len(commit["parents"]) == want and msg.startswith("merge ") and " via merge queue" in msg)


def check_bypass(gh, cfg: dict, now: dt.datetime, state: dict) -> tuple[list[dict], str, str]:
    """Target commits since the last run (first parent only: a branch's own commits arrive through the queue's merge)
    that the queue did not make. Returns (new bypasses, target head, a note when the walk did not end cleanly)."""
    target = cfg["queue"]["target"]
    head = gh.get(f"/commits/{urllib.parse.quote(target, safe='')}")
    last = state.get("target")
    found, note, c = [], "", head
    for _ in range(cfg["max_scan_commits"]):
        if c["sha"] == last:
            break
        if last is None and hours(now, c["commit"]["committer"]["date"]) > cfg["first_run_lookback_hours"]:
            break
        if not by_queue(c, cfg):
            how = "merge button" if c["commit"]["committer"]["email"] == WEB_FLOW_EMAIL else "direct push"
            prs = [p["number"] for p in gh.call("GET", f"/commits/{c['sha']}/pulls", allow=(404, 422)) or []]
            found.append({"sha": c["sha"], "title": c["commit"]["message"].split("\n", 1)[0], "how": how,
                          "prs": prs, "seen": now.strftime("%Y-%m-%dT%H:%M:%SZ")})
        if not c["parents"]:
            break
        c = gh.get(f"/commits/{c['parents'][0]['sha']}")
    else:
        if last is not None:
            note = (f"the last head seen, {last[:12]}, is not among the last {cfg['max_scan_commits']} first-parent "
                    f"commits of `{target}`: history rewritten, or more than that landed since the last run")
    return found, head["sha"], note


def check_main(gh, cfg: dict) -> list[dict]:
    """Workflows whose newest decided push run on the target is red. A workflow runs on push to the target when
    GitHub has push runs of it on that branch (its `on: push: branches:` names it); the others return no runs. Each
    red workflow comes with the first run of its red streak (the "since") among the last `main_red_runs` runs."""
    target = cfg["queue"]["target"]
    red = set(cfg["red_conclusions"])
    decides = red | {"success"}
    out = []
    flows = gh.get("/actions/workflows", per_page=100)["workflows"]
    for wf in sorted(flows, key=lambda f: (f["name"], f["path"])):
        if wf["state"] != "active" or not wf["path"].startswith(".github/workflows/"):
            continue
        runs = gh.get(f"/actions/workflows/{wf['id']}/runs", branch=target, event="push", status="completed",
                      per_page=cfg["main_red_runs"])["workflow_runs"]
        decided = [r for r in runs if r["conclusion"] in decides]
        streak = list(itertools.takewhile(lambda r: r["conclusion"] in red, decided))  # the newest red runs
        if not streak:
            continue  # green: the newest decided run succeeded (or none decided yet)
        first = streak[-1]
        out.append({"workflow": wf["name"], "sha": first["head_sha"], "time": first["created_at"],
                    "url": first["html_url"], "latest": decided[0]["html_url"]})
    return out


def red_row(r: dict) -> str:
    when = r["time"][:16].replace("T", " ")
    latest = f" (latest: {r['latest']})" if r["latest"] != r["url"] else ""
    return f"main is red since {r['sha'][:12]} {when} UTC: {clean(r['workflow'])} {clean(r['url'])}{clean(latest)}"


def bypass_row(b: dict) -> str:
    prs = ", ".join(f"#{n}" for n in b["prs"]) or "no pull request"
    return f"{b['sha'][:12]} {clean(b['title'])} ({prs}): {b['how']}, seen {b['seen'][:16].replace('T', ' ')} UTC"


SECTIONS = (
    ("old", "Open pull requests older than {pr_max_age_hours} h"),
    ("stacked", "Stacked pull requests (base is not {target})"),
    ("behind", "Pull request branches more than {max_behind_commits} commits behind {target}"),
    ("many", "More than {max_open_prs} open non-draft pull requests"),
    ("tags", "Approvals stuck in the queue (older than {tag_max_age_hours} h)"),
    ("bypass", "Landed on {target} without the queue (merge button or direct push)"),
)


def collect(gh, cfg: dict, now: dt.datetime, state: dict) -> tuple[dict[str, list[str]], dict]:
    found = check_prs(gh, cfg, now)
    found["tags"] = check_tags(gh, cfg, now)
    new, head, note = check_bypass(gh, cfg, now, state)
    kept = [b for b in state.get("bypass", []) if isinstance(b, dict) and "seen" in b
            and hours(now, b["seen"]) < cfg["bypass_keep_hours"]]
    seen = {b["sha"] for b in kept}
    bypass = kept + [b for b in new if b["sha"] not in seen]
    found["bypass"] = [bypass_row(b) for b in bypass] + ([clean(note)] if note else [])
    found["red"] = [red_row(r) for r in check_main(gh, cfg)]
    return found, {"target": head, "bypass": bypass}


def render(found: dict[str, list[str]], state: dict, cfg: dict, now: dt.datetime, run_url: str) -> str:
    fmt = {**cfg, "target": f"`{cfg['queue']['target']}`"}
    when = now.strftime("%Y-%m-%d %H:%M UTC")
    red = [f"**{r}**" for r in found.get("red", [])]
    out = red + ([""] if red else []) + ["Kept up to date by the flow watchdog (`tools/watchdog`, ADR 028). Rules: AGENTS.md \"Flow\"; "
           "thresholds: `tools/watchdog/config.toml`.", "",
           f"Last run: {when}" + (f", {run_url}" if run_url else "") + "."]
    if not any(found.values()):
        out += ["", "All clear."]
    for key, heading in SECTIONS:
        rows = found.get(key, [])
        if rows:
            out += ["", f"## {heading.format(**fmt)} ({len(rows)})", ""]
            out += [f"- {r}" for r in rows[: cfg["max_rows"]]]
            if len(rows) > cfg["max_rows"]:
                out.append(f"- ... and {len(rows) - cfg['max_rows']} more")
    out += ["", f"<!-- flow-watchdog-state {json.dumps(state, sort_keys=True)} -->"]
    return "\n".join(out) + "\n"


# ---- the one issue -----------------------------------------------------------------------------------------------

def read_state(body: str | None) -> dict:
    m = STATE_RE.findall(body or "")
    try:
        state = json.loads(m[-1]) if m else {}
    except json.JSONDecodeError:
        return {}
    return state if isinstance(state, dict) else {}


def find_issue(gh, cfg: dict) -> dict | None:
    """The open issue with the label (lowest number, if someone opened a second), else the newest closed one."""
    issues = [i for i in gh.get_all("/issues", labels=cfg["label"], state="all") if "pull_request" not in i]
    opened = sorted((i for i in issues if i["state"] == "open"), key=lambda i: i["number"])
    closed = sorted((i for i in issues if i["state"] != "open"), key=lambda i: -i["number"])
    return (opened or closed or [None])[0]


def plan(issue: dict | None, problems: bool, body: str, old_state: dict, new_state: dict) -> tuple[str, dict | None]:
    """What to write: (action, request body). Actions: none, open, edit, close, reopen."""
    if issue is None:
        return ("open", {"body": body}) if problems else ("none", None)
    if issue["state"] == "open":
        return ("edit", {"body": body}) if problems else ("close", {"body": body, "state": "closed",
                                                                   "state_reason": "completed"})
    if problems:
        return "reopen", {"body": body, "state": "open"}
    # Closed and clear: keep the saved state current (the head seen last), without touching anything else.
    return ("edit", {"body": body}) if new_state != old_state else ("none", None)


def label_plan(issue: dict | None, red: bool, cfg: dict) -> str:
    """The main-red label: "add" while main is red, "remove" once it is green, "none" when the issue already agrees
    (a new issue gets the label with its POST)."""
    if issue is None:
        return "none"
    has = cfg["main_red_label"] in {lb["name"] for lb in issue.get("labels", [])}
    if red and not has:
        return "add"
    if has and not red:
        return "remove"
    return "none"


def apply(gh, cfg: dict, issue: dict | None, action: str, req: dict | None, red: bool = False) -> str:
    if action == "open":
        labels = [cfg["label"]] + ([cfg["main_red_label"]] if red else [])
        made = gh.call("POST", "/issues", body={**req, "title": cfg["title"], "labels": labels})
        return f"opened #{made['number']}"
    done = "nothing to write"
    if action != "none":
        gh.call("PATCH", f"/issues/{issue['number']}", body=req)
        done = f"{action} #{issue['number']}"
    label = label_plan(issue, red, cfg)
    if label == "add":
        gh.call("POST", f"/issues/{issue['number']}/labels", body={"labels": [cfg["main_red_label"]]})
        done += f", label {cfg['main_red_label']} added"
    if label == "remove":
        name = urllib.parse.quote(cfg["main_red_label"], safe="")
        gh.call("DELETE", f"/issues/{issue['number']}/labels/{name}", allow=(404,))
        done += f", label {cfg['main_red_label']} removed"
    return done


def run(gh, cfg: dict, now: dt.datetime, run_url: str = "", dry_run: bool = False) -> tuple[str, str]:
    issue = find_issue(gh, cfg)
    old = read_state(issue and issue.get("body"))
    found, new = collect(gh, cfg, now, old)
    body = render(found, new, cfg, now, run_url)
    action, req = plan(issue, any(found.values()), body, old, new)
    red = bool(found.get("red"))
    if dry_run:
        label = label_plan(issue, red, cfg)
        return f"would {action}" + (f", {label} label {cfg['main_red_label']}" if label != "none" else ""), body
    return apply(gh, cfg, issue, action, req, red), body


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--dry-run", action="store_true", help="read only: print the issue body, write nothing")
    a = ap.parse_args(argv)
    env = os.environ
    try:
        gh = GitHub(env.get("GITHUB_API_URL", "https://api.github.com"), env.get("GITHUB_REPOSITORY", ""),
                    env.get("GITHUB_TOKEN", ""))
        result, body = run(gh, load_config(), dt.datetime.now(dt.timezone.utc), env.get("WATCHDOG_RUN_URL", ""),
                           a.dry_run)
    except ApiError as e:
        print(f"watchdog: {e}", file=sys.stderr)
        return 1
    print(body)
    print(f"watchdog: {result}")
    if env.get("GITHUB_STEP_SUMMARY"):
        with open(env["GITHUB_STEP_SUMMARY"], "a") as f:
            f.write(f"# Flow watchdog: {result}\n\n{body}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
