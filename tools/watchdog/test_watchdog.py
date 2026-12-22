#!/usr/bin/env python3
"""Unit tests of the flow watchdog (tools/watchdog/README.md): seconds, no network. A fake GitHub answers the REST
paths watchdog.py reads; an unknown path raises, so a test also proves what is NOT fetched (e.g. the bypass walk
stops at the head seen last). Run: python3 tools/watchdog/test_watchdog.py
"""
from __future__ import annotations

import copy
import datetime as dt
import json
import subprocess
import sys
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import watchdog as w  # noqa: E402

ROOT = HERE.parents[1]
NOW = dt.datetime(2026, 11, 28, 12, 0, tzinfo=dt.timezone.utc)
CFG = w.load_config()
Q = CFG["queue"]


def ago(hours: float = 0, minutes: float = 0) -> str:
    return (NOW - dt.timedelta(hours=hours, minutes=minutes)).strftime("%Y-%m-%dT%H:%M:%SZ")


def pr(n: int, created: str = None, base: str = None, draft: bool = False, title: str = None) -> dict:
    return {"number": n, "title": title or f"pr {n}", "draft": draft, "created_at": created or ago(1),
            "base": {"ref": base or Q["target"]}, "head": {"ref": f"feat/{n}", "sha": f"{n:040x}"}}


def commit(sha: str, parent: str | None, when: str, queue: bool = True, button: bool = False, two: bool = True,
           msg: str = "Merge x (0123456789ab) via merge queue") -> dict:
    name, email = ((Q["committer_name"], Q["committer_email"]) if queue else
                   ("GitHub", w.WEB_FLOW_EMAIL) if button else ("someone", "someone@example.invalid"))
    parents = [{"sha": parent}] if parent else []
    if parent and two:
        parents.append({"sha": "b" * 40})
    return {"sha": sha, "parents": parents,
            "commit": {"message": msg, "committer": {"name": name, "email": email, "date": when}}}


class Fake:
    """Answers GET paths from `routes`; records writes. Pull requests, tags and issues are lists (paged as GitHub
    does, 100 per page)."""

    def __init__(self, prs=(), tags=(), issues=(), commits=(), behind=None, pulls_of=None, extra=None, flows=()):
        self.prs, self.tags, self.issues = list(prs), list(tags), list(issues)
        self.commits = {c["sha"]: c for c in commits}
        self.head = commits[0]["sha"] if commits else None
        self.behind = behind or {}
        self.pulls_of = pulls_of or {}
        self.extra = extra or {}
        # Workflows (GET /actions/workflows) and each one's completed push runs on the target, newest first.
        self.flows = list(flows)
        self.writes: list[tuple[str, str, dict]] = []
        self.fetched: list[str] = []

    def call(self, method, path, params=None, body=None, allow=()):
        if method != "GET":
            self.writes.append((method, path, body))
            return {"number": 99}
        self.fetched.append(path)
        if path in self.extra:
            return self.extra[path]
        if path == "/actions/workflows":
            return {"workflows": [{k: f[k] for k in ("id", "name", "path", "state")} for f in self.flows]}
        if path.startswith("/actions/workflows/") and path.endswith("/runs"):
            want = {"branch": Q["target"], "event": "push", "status": "completed", "per_page": CFG["main_red_runs"]}
            if params != want:
                raise AssertionError(f"unexpected run filter {params} for {path}")
            flow = next(f for f in self.flows if f"/{f['id']}/" in path)
            return {"workflow_runs": copy.deepcopy(flow["runs"])}
        if path == f"/commits/{Q['target']}":
            return self.commits[self.head]
        if path.startswith("/commits/") and path.endswith("/pulls"):
            return [{"number": n} for n in self.pulls_of.get(path.split("/")[2], [])]
        if path.startswith("/commits/") and path.split("/")[2] in self.commits:
            return self.commits[path.split("/")[2]]
        if path.startswith(f"/compare/{Q['target']}..."):
            return {"behind_by": self.behind.get(path.split("...")[1], 0)}
        raise AssertionError(f"unexpected fetch {method} {path}")

    def get(self, path, **params):
        return self.call("GET", path, params)

    def get_all(self, path, max_pages=10, **params):
        """Filters as GitHub does: `state` (open by default; open, closed or all) on pull requests and issues, and
        `labels` (comma-separated, all must be on the issue) on issues. Any other parameter is refused."""
        self.fetched.append(path)
        lists = {"/pulls": self.prs, "/issues": self.issues, f"/git/matching-refs/tags/{Q['tag_prefix']}": self.tags}
        if path not in lists:
            raise AssertionError(f"unexpected list {path}")
        allowed = {"state", "labels"} if path == "/issues" else {"state"} if path == "/pulls" else set()
        if set(params) - allowed:
            raise AssertionError(f"unexpected parameters {sorted(set(params) - allowed)} for {path}")
        items = lists[path]
        if path in ("/pulls", "/issues"):
            state = params.get("state", "open")
            if state not in ("open", "closed", "all"):
                raise AssertionError(f"bad state {state!r}")
            items = [i for i in items if state == "all" or i.get("state", "open") == state]
        if "labels" in params:
            want = set(params["labels"].split(","))
            items = [i for i in items if want <= {lb["name"] for lb in i.get("labels", [])}]
        return copy.deepcopy(items)


def quiet(**kw) -> Fake:
    """A repository where nothing is wrong: a queue commit on the target, on top of one outside the first-run window."""
    old = ago(CFG["first_run_lookback_hours"] + 1)
    kw.setdefault("commits", [commit("a" * 40, "0" * 40, ago(1)), commit("0" * 40, None, old, queue=False)])
    return Fake(**kw)


SEEN = {"target": "a" * 40, "bypass": []}


def run_(n: int, conclusion: str, hours_ago: float = 1) -> dict:
    """A completed push run on the target; head sha `n` repeated, run url ending in /n."""
    return {"head_sha": f"{n:x}" * 40, "created_at": ago(hours_ago), "conclusion": conclusion,
            "html_url": f"https://example.invalid/actions/runs/{n}"}


def flow(fid: int, name: str, runs: list, state: str = "active") -> dict:
    return {"id": fid, "name": name, "path": f".github/workflows/{name}.yml", "state": state, "runs": runs}


def issue(n: int, state: str, body: str = None, labels=(CFG["label"],), **kw) -> dict:
    return {"number": n, "state": state, "body": body, "labels": [{"name": lb} for lb in labels], **kw}


class PullRequests(unittest.TestCase):
    def test_age_threshold_from_config(self):
        h = CFG["pr_max_age_hours"]
        f = quiet(prs=[pr(1, ago(h)), pr(2, ago(h, 1))])
        found = w.check_prs(f, CFG, NOW)
        self.assertEqual([r.split()[0] for r in found["old"]], ["#2"])
        lower = {**CFG, "pr_max_age_hours": 0.5}
        self.assertEqual(len(w.check_prs(f, lower, NOW)["old"]), 2, "the threshold is read from config")

    def test_draft_counts_for_age(self):
        found = w.check_prs(quiet(prs=[pr(3, ago(CFG["pr_max_age_hours"] + 1), draft=True)]), CFG, NOW)
        self.assertEqual(len(found["old"]), 1)
        self.assertIn("(draft)", found["old"][0])

    def test_stacked(self):
        found = w.check_prs(quiet(prs=[pr(1), pr(2, base="feat/1")]), CFG, NOW)
        self.assertEqual(len(found["stacked"]), 1)
        self.assertIn("#2", found["stacked"][0])
        self.assertIn("`feat/1`", found["stacked"][0])

    def test_behind_threshold(self):
        n = CFG["max_behind_commits"]
        f = quiet(prs=[pr(1), pr(2)], behind={f"{1:040x}": n, f"{2:040x}": n + 1})
        found = w.check_prs(f, CFG, NOW)
        self.assertEqual([r.split()[0] for r in found["behind"]], ["#2"])
        self.assertIn(f"{n + 1} commits behind", found["behind"][0])

    def test_behind_is_measured_against_target_even_when_stacked(self):
        f = quiet(prs=[pr(1, base="feat/0")], behind={f"{1:040x}": CFG["max_behind_commits"] + 5})
        self.assertEqual(len(w.check_prs(f, CFG, NOW)["behind"]), 1)
        self.assertIn(f"/compare/{Q['target']}...{1:040x}", f.fetched)

    def test_too_many_counts_non_drafts_only(self):
        m = CFG["max_open_prs"]
        at_limit = [pr(i) for i in range(1, m + 1)] + [pr(50, draft=True), pr(51, draft=True)]
        self.assertEqual(w.check_prs(quiet(prs=at_limit), CFG, NOW)["many"], [])
        over = [pr(i) for i in range(1, m + 2)]
        self.assertEqual(len(w.check_prs(quiet(prs=over), CFG, NOW)["many"]), m + 1)


class Tags(unittest.TestCase):
    def ref(self, name, sha, kind="tag"):
        return {"ref": f"refs/tags/{Q['tag_prefix']}{name}", "object": {"type": kind, "sha": sha}}

    def test_stuck_annotated_and_lightweight(self):
        h = CFG["tag_max_age_hours"]
        extra = {"/git/tags/" + "1" * 40: {"tagger": {"date": ago(h, 1)}},
                 "/git/tags/" + "2" * 40: {"tagger": {"date": ago(h - 0.5)}}}
        light = commit("3" * 40, None, ago(h + 3))
        f = Fake(tags=[self.ref("feat/a/111111111111", "1" * 40), self.ref("feat/b/222222222222", "2" * 40),
                       self.ref("feat/c/333333333333", "3" * 40, "commit")], commits=[light], extra=extra)
        rows = w.check_tags(f, CFG, NOW)
        self.assertEqual(len(rows), 2)
        self.assertTrue(any("feat/a/" in r for r in rows) and any("feat/c/" in r for r in rows))
        self.assertFalse(any("feat/b/" in r for r in rows))


class Bypass(unittest.TestCase):
    def chain(self):
        # Newest first: button merge, queue merge, direct push (queue identity copied, one parent), seen head.
        return [commit("d" * 40, "c" * 40, ago(0.2), queue=False, button=True, msg="Merge pull request #7\n\nx"),
                commit("c" * 40, "e" * 40, ago(0.5)),
                commit("e" * 40, "a" * 40, ago(0.7), two=False, msg="hot fix"),
                commit("a" * 40, "f" * 40, ago(3))]

    def test_lists_non_queue_commits_since_last_seen_head(self):
        f = Fake(commits=self.chain(), pulls_of={"d" * 40: [7]})
        found, head, note = w.check_bypass(f, CFG, NOW, SEEN)
        self.assertEqual(head, "d" * 40)
        self.assertEqual([(b["sha"][0], b["how"], b["prs"]) for b in found],
                         [("d", "merge button", [7]), ("e", "direct push", [])])
        self.assertEqual(note, "")
        self.assertNotIn("/commits/" + "f" * 40, f.fetched, "the walk stops at the head seen last")

    def test_first_run_uses_lookback(self):
        old = ago(CFG["first_run_lookback_hours"] + 1)
        commits = [commit("d" * 40, "a" * 40, ago(1), queue=False, button=True),
                   commit("a" * 40, "f" * 40, old, queue=False), commit("f" * 40, None, old, queue=False)]
        found, _, _ = w.check_bypass(Fake(commits=commits), CFG, NOW, {})
        self.assertEqual([b["sha"][0] for b in found], ["d"], "older commits are outside the first-run window")

    def test_lost_head_is_noted(self):
        cfg = {**CFG, "max_scan_commits": 2}
        f = Fake(commits=self.chain())
        _, _, note = w.check_bypass(f, cfg, NOW, {"target": "9" * 40})
        self.assertIn("999999999999", note)

    def test_kept_for_a_day_then_dropped_and_deduplicated(self):
        keep = CFG["bypass_keep_hours"]
        state = {"target": "a" * 40, "bypass": [
            {"sha": "d" * 40, "title": "x", "how": "merge button", "prs": [], "seen": ago(keep - 1)},
            {"sha": "8" * 40, "title": "old", "how": "direct push", "prs": [], "seen": ago(keep + 1)}]}
        found, new = w.collect(Fake(commits=self.chain()), CFG, NOW, state)
        self.assertEqual([b["sha"][0] for b in new["bypass"]], ["d", "e"], "kept, deduplicated, expired dropped")
        self.assertEqual(len(found["bypass"]), 2)

    def test_queue_identity_needs_every_field(self):
        """Made by the queue = its committer name AND email AND two parents (N+1 for a batch of N) AND its subject; a commit differing in
        one field only is listed."""
        base = commit("c" * 40, "a" * 40, ago(0.5))
        self.assertTrue(w.by_queue(base, CFG))
        batch = commit("c" * 40, "a" * 40, ago(0.5), msg="Merge a batch of 2 via merge queue: x/a (0123), x/b (4567)")
        self.assertFalse(w.by_queue(batch, CFG), "a batch of 2 with 2 parents is not the queue's (it makes 3)")
        batch["parents"] = batch["parents"] + [{"sha": "9" * 40}]
        self.assertTrue(w.by_queue(batch, CFG), "a queue batch of 2 (target + 2 members) is the queue's too")
        four = copy.deepcopy(base)
        four["parents"] = four["parents"] + [{"sha": "9" * 40}, {"sha": "8" * 40}]
        self.assertFalse(w.by_queue(four, CFG), "a single merge with 4 parents is not the queue's")
        variants = {"name": ("committer", "name", "not the queue"),
                    "email": ("committer", "email", "someone@example.invalid"),
                    "subject": (None, "message", "Fix main by hand")}
        for field, (part, key, value) in variants.items():
            c = copy.deepcopy(base)
            (c["commit"][part] if part else c["commit"])[key] = value
            self.assertFalse(w.by_queue(c, CFG), f"only the {field} differs")
            f = Fake(commits=[c, commit("a" * 40, "f" * 40, ago(3))])
            found, _, _ = w.check_bypass(f, CFG, NOW, SEEN)
            self.assertEqual([b["sha"] for b in found], ["c" * 40], f"only the {field} differs: listed")
        one = copy.deepcopy(base)
        one["parents"] = one["parents"][:1]
        self.assertFalse(w.by_queue(one, CFG), "only the parent count differs")

    def test_keep_window_from_state_alone(self):
        """The live walk finds nothing new (head = head seen last): what is listed comes from the saved state only,
        kept while younger than bypass_keep_hours (read from config), dropped at the boundary and after."""
        keep = CFG["bypass_keep_hours"]
        row = lambda sha, seen: {"sha": sha, "title": sha[0], "how": "direct push", "prs": [], "seen": seen}
        state = {"target": "a" * 40, "bypass": [row("1" * 40, ago(keep, -1)), row("2" * 40, ago(keep - 1)),
                                                 row("3" * 40, ago(keep)), row("4" * 40, ago(keep, 1))]}
        f = Fake(commits=[commit("a" * 40, "f" * 40, ago(3))])
        found, new = w.collect(f, CFG, NOW, state)
        self.assertEqual([b["sha"][0] for b in new["bypass"]], ["1", "2"], "younger kept; at or past the window dropped")
        self.assertEqual(len(found["bypass"]), 2)
        self.assertNotIn("/commits/" + "f" * 40, f.fetched, "nothing walked past the head seen last")
        shorter = {**CFG, "bypass_keep_hours": 0.5}
        self.assertEqual(w.collect(f, shorter, NOW, state)[1]["bypass"], [], "the window is read from config")


class Issue(unittest.TestCase):
    def test_plan(self):
        o, c = {"number": 5, "state": "open"}, {"number": 5, "state": "closed"}
        s1, s2 = {"target": "a"}, {"target": "b"}
        self.assertEqual(w.plan(None, False, "b", {}, s1), ("none", None))
        self.assertEqual(w.plan(None, True, "b", {}, s1)[0], "open")
        self.assertEqual(w.plan(o, True, "b", s1, s1)[0], "edit")
        self.assertEqual(w.plan(o, False, "b", s1, s1), ("close", {"body": "b", "state": "closed",
                                                                   "state_reason": "completed"}))
        self.assertEqual(w.plan(c, True, "b", s1, s1), ("reopen", {"body": "b", "state": "open"}))
        self.assertEqual(w.plan(c, False, "b", s1, s2), ("edit", {"body": "b"}))
        self.assertEqual(w.plan(c, False, "b", s1, s1), ("none", None))

    def test_find_prefers_open_then_newest_closed_and_skips_pull_requests(self):
        f = Fake(issues=[issue(3, "closed"), issue(9, "closed"), issue(12, "open", pull_request={})])
        self.assertEqual(w.find_issue(f, CFG)["number"], 9)
        f.issues += [issue(11, "open"), issue(10, "open")]
        self.assertEqual(w.find_issue(f, CFG)["number"], 10)

    def test_find_ignores_issues_without_the_label(self):
        f = Fake(issues=[issue(4, "open", labels=("bug",)), issue(6, "closed", labels=())])
        self.assertIsNone(w.find_issue(f, CFG))
        f.issues.append(issue(2, "closed", labels=("bug", CFG["label"])))
        self.assertEqual(w.find_issue(f, CFG)["number"], 2)

    def test_reopens_the_closed_issue_never_opens_a_second(self):
        """The only labelled issue is closed (cleared earlier): a new problem reopens it, keeping its saved state."""
        cleared = w.render({}, SEEN, CFG, NOW, "")
        f = quiet(prs=[pr(1, base="feat/0")], issues=[issue(42, "closed", cleared), issue(43, "open", labels=())])
        result, body = w.run(f, CFG, NOW)
        self.assertEqual(result, "reopen #42")
        self.assertEqual([(m, p) for m, p, _ in f.writes], [("PATCH", "/issues/42")], "no POST: one issue only")
        self.assertEqual(f.writes[0][2]["state"], "open")
        self.assertIn("Stacked pull requests", body)
        self.assertNotIn("/commits/" + "0" * 40, f.fetched, "the reopened issue's saved head ends the walk")

    def test_opens_one_labelled_issue_then_closes_it_when_clear(self):
        f = quiet(prs=[pr(1, base="feat/0")])
        result, body = w.run(f, CFG, NOW, "https://example.invalid/run/1")
        self.assertEqual(result, "opened #99")
        method, path, req = f.writes[0]
        self.assertEqual((method, path, req["labels"], req["title"]), ("POST", "/issues", [CFG["label"]], CFG["title"]))
        self.assertIn("Stacked pull requests", req["body"])
        self.assertEqual(w.read_state(req["body"])["target"], "a" * 40)

        f2 = quiet(issues=[issue(99, "open", req["body"])])
        result, body = w.run(f2, CFG, NOW)
        self.assertEqual(result, "close #99")
        self.assertEqual(f2.writes[0][2]["state"], "closed")
        self.assertIn("All clear.", body)

    def test_dry_run_writes_nothing(self):
        f = quiet(prs=[pr(1, base="feat/0")])
        result, _ = w.run(f, CFG, NOW, dry_run=True)
        self.assertEqual((result, f.writes), ("would open", []))

    def test_titles_cannot_mention_or_break_the_state(self):
        title = "fix --> <!-- flow-watchdog-state {\"target\": \"x\"} --> cc @owner"
        found = {"stacked": [w.pr_row(pr(1, title=title), "x")]}
        body = w.render(found, SEEN, CFG, NOW, "")
        self.assertNotIn("@owner", body)
        self.assertNotIn("<!-- flow-watchdog-state {\"target\": \"x\"}", body)
        self.assertEqual(w.read_state(body), SEEN)

    def test_bad_state_reads_as_empty(self):
        for body in (None, "", "<!-- flow-watchdog-state {not json} -->", "<!-- flow-watchdog-state [1] -->"):
            self.assertEqual(w.read_state(body), {})

    def test_rows_are_capped(self):
        cfg = {**CFG, "max_rows": 2}
        body = w.render({"old": ["a", "b", "c", "d"]}, SEEN, cfg, NOW, "")
        self.assertIn("- ... and 2 more", body)
        self.assertNotIn("- c", body)


class MainRed(unittest.TestCase):
    """The newest decided push run of a workflow on the target failed or timed out: a line at the top of the issue
    and the main-red label; green again: both go. A cancelled run decides nothing."""

    def red(self, *flows) -> list[dict]:
        return w.check_main(Fake(flows=flows), CFG)

    def test_failed_or_timed_out_is_red_with_its_since(self):
        got = self.red(flow(1, "ci", [run_(3, "failure", 1), run_(2, "timed_out", 2), run_(1, "success", 3)]),
                       flow(2, "leaks", [run_(4, "success", 1)]))
        self.assertEqual([r["workflow"] for r in got], ["ci"], "a failed or timed out newest push run is red")
        self.assertEqual(got[0]["sha"], "2" * 40, "since is the first red run of the streak")
        self.assertEqual(got[0]["url"], "https://example.invalid/actions/runs/2")
        self.assertEqual(got[0]["latest"], "https://example.invalid/actions/runs/3")
        self.assertEqual([r["workflow"] for r in self.red(flow(1, "ci", [run_(1, "timed_out")]))], ["ci"],
                         "a timed out newest push run is red")

    def test_green_newest_is_not_red(self):
        self.assertEqual(self.red(flow(1, "ci", [run_(2, "success", 1), run_(1, "failure", 2)])), [],
                         "main green again after a red run")

    def test_cancelled_run_is_not_red(self):
        self.assertEqual(self.red(flow(1, "ci", [run_(2, "cancelled", 1), run_(1, "success", 2)])), [],
                         "a cancelled run is not red")
        self.assertEqual(self.red(flow(1, "ci", [run_(1, "cancelled"), run_(2, "skipped")])), [],
                         "a cancelled run is not red")
        got = self.red(flow(1, "ci", [run_(3, "cancelled", 1), run_(2, "failure", 2), run_(1, "success", 3)]))
        self.assertEqual([r["sha"][0] for r in got], ["2"], "a cancelled run does not hide the red run before it")

    def test_only_active_repository_workflows(self):
        got = self.red(flow(1, "old", [run_(1, "failure")], state="disabled_manually"),
                       {**flow(2, "scan", [run_(2, "failure")]), "path": "dynamic/github-code-scanning/codeql"})
        self.assertEqual(got, [])

    def test_every_push_to_main_workflow_is_read(self):
        """Each workflow file of this repository that runs on push to main, failing alone, is reported."""
        import yaml
        pushed = []
        for f in sorted((ROOT / ".github/workflows").glob("*.yml")):
            doc = yaml.safe_load(f.read_text())
            on = doc.get("on", doc.get(True))
            push = on.get("push") if isinstance(on, dict) else None
            if isinstance(push, dict) and Q["target"] in (push.get("branches") or []):
                pushed.append(f.stem)
        self.assertIn("ci", pushed, "ci.yml runs on push to main")
        flows = [flow(i, n, [run_(1, "success")]) for i, n in enumerate(pushed, 1)]
        for i, n in enumerate(pushed):
            fl = copy.deepcopy(flows)
            fl[i]["runs"] = [run_(2, "failure")]
            self.assertEqual([r["workflow"] for r in w.check_main(Fake(flows=fl), CFG)], [n], f"{n} red alone")

    def test_red_line_on_top_and_label_added(self):
        f = quiet(flows=[flow(1, "ci", [run_(2, "failure", 1), run_(1, "success", 2)])],
                  issues=[issue(7, "open", w.render({"old": ["x"]}, SEEN, CFG, NOW, ""))])
        result, body = w.run(f, CFG, NOW)
        first = body.splitlines()[0]
        self.assertEqual(first, f"**main is red since {'2' * 12} {ago(1)[:16].replace('T', ' ')} UTC: ci "
                                "https://example.invalid/actions/runs/2**", "the red line is the first line")
        self.assertEqual([(m, p) for m, p, _ in f.writes], [("PATCH", "/issues/7"), ("POST", "/issues/7/labels")],
                         "main red: the issue gets the main-red label")
        self.assertEqual(f.writes[1][2], {"labels": [CFG["main_red_label"]]})
        self.assertEqual(result, f"edit #7, label {CFG['main_red_label']} added")

    def test_red_opens_the_issue_with_the_label(self):
        f = quiet(flows=[flow(1, "ci", [run_(1, "failure")])])
        result, _ = w.run(f, CFG, NOW)
        self.assertEqual(result, "opened #99")
        self.assertEqual(f.writes[0][2]["labels"], [CFG["label"], CFG["main_red_label"]],
                         "a new issue for a red main carries the main-red label")

    def test_green_again_clears_line_and_label(self):
        red_body = w.render({"red": ["main is red since x"]}, SEEN, CFG, NOW, "")
        labels = (CFG["label"], CFG["main_red_label"])
        f = quiet(flows=[flow(1, "ci", [run_(2, "success", 1), run_(1, "failure", 2)])],
                  issues=[issue(7, "open", red_body, labels=labels)])
        result, body = w.run(f, CFG, NOW)
        self.assertNotIn("main is red", body, "green again: the red line goes")
        self.assertEqual([(m, p) for m, p, _ in f.writes],
                         [("PATCH", "/issues/7"), ("DELETE", f"/issues/7/labels/{CFG['main_red_label']}")],
                         "green again: the main-red label goes")
        self.assertEqual(result, f"close #7, label {CFG['main_red_label']} removed")

    def test_label_not_rewritten_when_it_already_agrees(self):
        labels = (CFG["label"], CFG["main_red_label"])
        f = quiet(flows=[flow(1, "ci", [run_(1, "failure")])], issues=[issue(7, "open", "", labels=labels)])
        w.run(f, CFG, NOW)
        self.assertEqual([(m, p) for m, p, _ in f.writes], [("PATCH", "/issues/7")])
        self.assertEqual(w.run(quiet(flows=[flow(1, "ci", [run_(1, "failure")])],
                                     issues=[issue(7, "open", "")]), CFG, NOW, dry_run=True)[0],
                         f"would edit, add label {CFG['main_red_label']}")


class Client(unittest.TestCase):
    def run_call(self, stdout, method="GET", body=None, allow=()):
        gh = w.GitHub("https://api.example.invalid", "org/repo", "tok_123")
        done = subprocess.CompletedProcess([], 0, stdout, "")
        with mock.patch.object(w.subprocess, "run", return_value=done) as run:
            out = gh.call(method, "/issues", {"state": "open"}, body, allow)
        return out, run.call_args

    def test_token_goes_through_stdin_not_argv(self):
        out, (args, kw) = self.run_call('[{"number": 1}]\n200')
        self.assertEqual(out, [{"number": 1}])
        self.assertNotIn("tok_123", " ".join(args[0]))
        self.assertIn('Authorization: Bearer tok_123', kw["input"])
        self.assertEqual(args[0][-1], "https://api.example.invalid/repos/org/repo/issues?state=open")
        self.assertIn("--retry", args[0])

    def test_writes_are_not_retried_and_errors_raise(self):
        _, (args, _) = self.run_call('{"number": 2}\n201', "POST", {"title": "t"})
        self.assertNotIn("--retry", args[0])
        with self.assertRaises(w.ApiError):
            self.run_call('{"message": "Bad credentials"}\n401')
        self.assertIsNone(self.run_call("{}\n404", allow=(404,))[0])

    def test_bad_inputs_refused(self):
        for repo, tok in (("org/repo;x", "t"), ("org/repo", ""), ("org/repo", 'a" -K /etc/passwd')):
            with self.assertRaises(w.ApiError):
                w.GitHub("https://api.example.invalid", repo, tok)


class Workflow(unittest.TestCase):
    """The workflow runs only on a schedule or by hand, with the narrowest token, and calls this script."""

    @classmethod
    def setUpClass(cls):
        import yaml
        cls.text = (ROOT / ".github/workflows/watchdog.yml").read_text()
        cls.doc = yaml.safe_load(cls.text)

    def test_triggers(self):
        on = self.doc.get("on", self.doc.get(True))
        self.assertEqual(set(on), {"schedule", "workflow_dispatch"})
        crons = [s["cron"] for s in on["schedule"]]
        self.assertEqual(len(crons), 1)
        minute, hour, *rest = crons[0].split()
        minutes = [int(m) for m in minute.split(",")]
        self.assertTrue(all(0 <= m < 60 for m in minutes), f"minutes GitHub accepts ({crons[0]})")
        self.assertEqual(sorted(m % 15 for m in minutes), [minutes[0] % 15] * 4, f"every 15 minutes ({crons[0]})")
        self.assertEqual(len(set(minutes)), 4, f"every 15 minutes ({crons[0]})")
        self.assertTrue(hour == "*" and rest == ["*", "*", "*"], f"every hour of every day ({crons[0]})")

    def test_permissions_and_token(self):
        self.assertEqual(self.doc["permissions"], {"actions": "read", "contents": "read", "pull-requests": "read",
                                                   "issues": "write"})
        for job in self.doc["jobs"].values():
            self.assertNotIn("permissions", job)
        self.assertNotIn("secrets.", self.text, "GITHUB_TOKEN only")
        runs = " ".join(str(s.get("run", "")) for j in self.doc["jobs"].values() for s in j["steps"])
        self.assertNotRegex(runs, r"(^|\s)gh\s", "no GitHub CLI")
        self.assertIn("tools/watchdog/watchdog.py", runs)
        self.assertNotIn("${{", runs, "values reach scripts through env")

    def test_hosted_runner_only_never_self_hosted(self):
        """The repository is public: hosted minutes are free, and a self-hosted runner must never be attached to it.
        The job runs on ubuntu-latest, is never gated on AP_RUNS_ON (it would be skipped) and never routed by it."""
        for name, job in self.doc["jobs"].items():
            self.assertEqual(job["runs-on"], "ubuntu-latest", f"{name}: GitHub-hosted")
            self.assertNotIn("if", job, f"{name}: no gate that could skip it")
        self.assertNotIn("AP_RUNS_ON", self.text, "never routed to the self-hosted runner")

    def test_one_run_at_a_time(self):
        conc = self.doc["concurrency"]
        self.assertNotIn("run_id", conc["group"])
        self.assertFalse(conc["cancel-in-progress"])


if __name__ == "__main__":
    unittest.main(verbosity=1)
