# Flow watchdog

A plain script, not a model (ADR 028, step 6). Every hour, and on demand, `.github/workflows/watchdog.yml` runs
`watchdog.py`, which reads GitHub's REST API (curl, the run's `GITHUB_TOKEN`, no GitHub CLI) and keeps **one** issue
labelled `flow-watchdog` up to date. It lists:

| Section | Listed when | Rule (AGENTS.md "Flow") |
|---|---|---|
| Old pull requests | open (draft or not) longer than `pr_max_age_hours` | done means merged, or escalated |
| Stacked | the base is not `main` | no stacked branches |
| Behind | the head is more than `max_behind_commits` commits behind `main` (GitHub's compare, all commits) | stay close to main |
| Too many | more than `max_open_prs` open non-draft pull requests (all of them listed) | at most 4 in flight |
| Stuck approvals | an `approved/**` tag older than `tag_max_age_hours` (tagger date; commit date for a lightweight tag) | land through the queue |
| Without the queue | a first-parent commit of `main` since the last run that the queue did not make, kept for `bypass_keep_hours` | land through the queue only |

The issue is opened when something is listed, edited every run while anything stays, closed ("All clear.") when
nothing is, and reopened when something comes back. Thresholds live in [`config.toml`](config.toml); the target
branch, tag prefix and the queue's commit identity come from [`../merge-queue/config.toml`](../merge-queue/config.toml).

## "Without the queue"

The queue's merge commits have a fixed committer (`committer_name`, `committer_email`) and two parents. Any other
commit on `main`'s first-parent line is listed: `merge button` when GitHub's web flow made it, else `direct push`,
with the pull requests GitHub links to it. A branch's own commits are not listed: they reach `main` as the second
parent of a queue merge.

"Since the last run" is the `main` head saved in a hidden state block at the end of the issue body (the issue keeps
it while closed). With no state yet, the commits of the last `first_run_lookback_hours` are checked. When the saved
head is not among the last `max_scan_commits` first-parent commits (history rewritten), the section says so.

Limit, on purpose: anyone who can push can copy the queue's identity, so this makes a bypass **visible**; it does not
prevent one (ADR 028, "Known gap").

## Running it

```sh
python3 tools/watchdog/test_watchdog.py                     # unit tests, fake GitHub, no network (a ci.yml step)
GITHUB_TOKEN=... GITHUB_REPOSITORY=org/repo python3 tools/watchdog/watchdog.py --dry-run   # read only, prints the body
```

Needs Python 3.11 or newer (`tomllib`). The token reaches curl on stdin, never on its command line. Reads are
retried by curl; writes are not (a lost answer must not open a second issue).

## Minutes

One job of a few seconds per run, on the self-hosted runner only (`AP_RUNS_ON` set), where it costs no Actions
minutes. It never falls back to GitHub-hosted runners, where each run bills one minute (hourly is about 720 minutes a
month of the free plan's 2,000): with `AP_RUNS_ON` unset the job is skipped. `tools/ci/selftest.py` "routing" fails
on any hosted label in its `runs-on` or a missing `if: AP_RUNS_ON` gate.
