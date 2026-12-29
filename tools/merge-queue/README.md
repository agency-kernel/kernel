# Merge queue

Approved branches land on `main` without waiting for a person, on the free GitHub Actions quota. The queue is a
workflow plus a tag convention; it was built when the repository was private on the free plan, with no native merge
queue. The repository is public now, so GitHub's native merge queue is free too: it runs behind a switch, with this
tag queue as the fallback (below, "Native queue").

## Approving a branch

```sh
tools/merge-queue/approve.sh <branch>      # e.g. tools/merge-queue/approve.sh chore/merge-queue
```

It reads the branch head **on the remote** (not your local copy), tags that commit as
`approved/<branch>/<first 12 hex digits>` (annotated) and pushes the tag. The tag means: the independent review
(or the tier's self-review) passed for exactly this commit. Approve only after the review, and approve again after
any later push: the queue refuses an approval whose commit is no longer the branch head.

`approve.sh` runs `queue.py` with `python3` 3.9 or newer (the macOS default works): `queue.py` reads `config.toml`
with `tomllib` (3.11+), `tomli` when installed, or its own small reader for the plain keys the file uses. With no such
`python3` it stops with exit 69 and names the fix; `approve.sh --which-python` prints its pick. A failing
`approve.sh` is never a reason to use the merge button: the flow watchdog (`tools/watchdog`) lists every commit that
reaches `main` without the queue.

## What the queue does

`.github/workflows/merge-queue.yml` runs on every pushed `approved/**` tag and on manual dispatch, plus a fallback run
every 6 hours for approvals whose own run was dropped (with no tags it is one job that ends in seconds). One run at a time (`concurrency: merge-queue`, never cancelled). For each approval (oldest first)
`merge-queue-approval.yml` runs up to 3 attempts of:

1. **prepare** (read-only): the tag must still be on the remote, point at the commit its name says, and that commit
   must be the branch head. The merge of `main` + branch is built as a reproducible commit (fixed identity, message
   and date, no machine git config), so every runner builds the same hash. It also says which checks the merge needs.
2. **checks**, each in its own job, reused through `workflow_call` (nothing is copied):
   - the `always_checks` of `config.toml`, on every merge: `ci.yml` and `leaks.yml` (land refuses a run that did not
     require them all);
   - `licences.yml`, `s4-checks.yml`, `s8-metrics.yml` and `infra.yml` when the merge changes a path in their own `on.push.paths` (read from the
     workflow file, so the trigger and the queue cannot drift apart).

   Each called workflow checks out the queue's merge commit with `.github/actions/merge-queue-merge` and fails if
   it builds a different hash than prepare did.
3. **land** (the only job with `contents: write`, and the only one given a secret): land pushes with `MQ_PUSH_TOKEN`
   (fine-grained, this repository only, Contents + Workflows write); without it, workflow-touching branches must
   contain current `main`, since `GITHUB_TOKEN` may not push new workflow content. It checks again that the approval is
   current; if every required check is `success` (skipped or cancelled is not a pass) and `main` has not moved, it
   pushes the tested merge commit to `main` with a plain push (never forced: git refuses it if `main` moved). If
   `main` moved, the next attempt starts again from prepare. Right after a landed push it sets the commit status
   `merge-queue/tested` (success) on the merge with the job token (`statuses: write`, creator `github-actions[bot]`);
   it cannot come earlier, because GitHub knows the merge only once it is pushed. A failed mark is written in the
   log row, never raised: the push has happened.

| Outcome | Merged | Tag | Meaning |
|---|---|---|---|
| `landed` | yes | deleted | main is now the tested merge commit |
| `red` | no | deleted | a required check failed |
| `conflict` | no | deleted | the branch does not merge cleanly into main |
| `stale` | no | deleted | the branch moved after the approval (or during the checks): approve again |
| `merged` | no | deleted | the approved commit is already in main |
| `unnumbered` | no | deleted | a placeholder cannot be numbered (stale, malformed, a contract clash): see below |
| `main-placeholder` | no | kept | main itself has a placeholder: the approval waits until a branch that renames it lands |
| `invalid` | no | deleted | the tag name is not `approved/<branch>/<12 hex>` or does not match its commit |
| `incomplete` | no | kept | a required check was skipped or cancelled; the next run retries |
| `main-moved` | no | kept | main moved during the attempt; the next attempt retries |
| `gave-up` | no | kept | main moved in all 3 attempts; the next fallback or dispatched run retries |

## Batches

When two or more approvals wait, `select` puts **the batch of all of them** first (one approval spec: the tags joined
by spaces, which no ref name can hold), then each tag alone, as before. The batch goes through the same attempts:

- **prepare** keeps the members that are ready on the same `main` and merge onto each other, in order: `main` + A,
  then that + B, and so on, each numbered by `renumber.py` in turn. Those links never land: the batch is **one** merge
  commit of `main` and every member (parents: `main`, then each member's head) with the last link's tree, and its
  message keeps a `Merge <branch> (<sha>) via merge queue` line per member. So every commit `main` gets is a commit the
  checks ran on; a member that is red alone but green with another member never leaves a red commit on `main`'s
  first-parent history. Fewer than two such members: `batch-skip`, no checks run and no tag is touched. A member left
  out is named in the reason and lands (or fails) on its own entry. Only tags that parse join a batch; any other tag, one holding a comma included (git allows commas in ref names), runs alone and is refused as invalid and deleted.
- **checks** run once, on that merge commit: every check any member needs (chosen from `main`..merge). `--expect`
  checks each runner rebuilds the same commit.
- **land** pushes it only if every required check is `success` (ci and leaks among them), every member is still its
  approved head and `main` has not moved, and only if it rebuilds the very commit that was tested. Then each member's
  tag is deleted and gets its own `landed` row ("in a batch of N").

A batch that does not land deletes **no** tag and logs one row (`batch-red`, `batch-stale`, `batch-incomplete`,
`batch-gave-up`...; a `batch-skip` logs nothing, it ran no check). After a batch that was skipped or went stale, the same run's
single entries take each approval alone, exactly as without batches; after a red one, the next runs halve it ("Fail-fast
and triage"). After a landed batch those entries find their tag
gone and end in seconds (prepare and land only). So a batch never skips a check for any branch: it either passed all
of them together on the very commit that lands, or nothing changed.

Cost: one set of checks for N approvals (from N sets) when the batch is green; one extra set when it is red. A batch
always gets the full ci run (`tools/ci/changes.py` narrows only two-parent merges), even when every member changes
documents only. A batch is tested as a whole: a member that only passes together with another lands with it.

## Fail-fast and triage

An approval whose checks fail (a red branch, or a red batch) fails its leg of the approval matrix, and `fail-fast:
true` makes GitHub cancel the legs still waiting. The run ends, instead of retrying each approval alone for an hour
while newer approvals wait behind the concurrency group (4 Dec: one failed batch held the queue 60+ minutes). A red
single's tag is deleted as before; a red batch keeps every tag. `main-moved`, `stale` and the like fail no check, so
they do not end the run.

**The queue heals itself, by halves.** While the newest red batch still hides its red member, `select` makes the first
entry its first half, the second entry its second half, and batches every other approval after them. The good half lands
as one batch; the red one ends the run and is the newest red batch of the next, which halves it again, down to the one
red approval: alone, it loses its tag. One red branch of eight costs at most six check runs after the red batch before it is
out, and one more lands what is left; when it is in the second half, four of the others land with the first of them. The red member is out once one
of the batch went red alone, or left without a `landed` row (sent back by triage, or its branch moved): what is left
batches with the rest again. Each step needs a run: each approval's tag push, triage's dispatch, or the 6-hour schedule.
A dispatch with `exclude` (triage named the red member) batches the rest at once.

`tools/merge-queue/triage.py` only makes this sooner. It reads the newest log row from the queue's repository
(`--remote`, default `kernel`; or `--log FILE`) and each member's own pull request checks (`--status`, JSON
`{tag or branch: {"state": "success|failure|pending", "sha": "<head the checks ran on>"}}`). A failure counts only on
the approved head (the tag's short sha), so an old or stale failed run sends no good branch back. It prints a plan
and changes nothing; the land loop carries it out:

| Newest row | Plan |
|---|---|
| `batch-red`, a member red on its own | delete that member's tag (send it back to its lane), dispatch with `exclude` = it |
| `batch-red`, no member red, `--ci-fault` | hold: nothing deleted or dispatched; fix CI first (skill `queue-triage`) |
| `batch-red`, no member red | dispatch: the queue halves the batch, down to the red one, which loses its tag alone |
| `red` (single) | dispatch, so the approvals fail-fast cancelled do not wait for the schedule |

Runbook:

- **Land loop** (orchestrator machine), after a failed `merge-queue.yml` run:
  `python3 tools/merge-queue/triage.py --remote kernel --status member-status.json --repo <owner>/<repo>`, then run
  its `commands` with the queue's push credentials, and post the send-back in the red member's lane inbox.
- **By hand:** dispatch `merge-queue.yml` with the inputs `exclude` (space-separated tags) or `singles`
  (each approval alone, no batch and no halves).
- **Without the land loop:** the next runs halve the red batch; the red one loses its tag and the rest land. Without new
  approvals, each next run is the 6-hour schedule.

## Numbers at landing (lane P1)

A pull request is tested the same way: when its branch carries a placeholder, its own CI run
(`.github/actions/merge-queue-merge`, `queue.py pr-build`) checks out the queue's numbered merge of the same two
parents instead of GitHub's merge ref, so a branch's `contracts/vnext/` is compared with main's newest version
merged three ways (never a stale snapshot that needs a refresh), and a branch the queue would refuse as `unnumbered`
fails on its pull request already. Without a placeholder the checkout is GitHub's merge ref, as before. Self-test:
`case_pr_build`.

A branch adds a migration as `crates/kernel/migrations/NEXT_<slug>.sql` and a contract version as `contracts/vnext/`
with `docs/contract-vnext.md`. `build_merge` numbers them in the merge's own tree (`renumber.py`, git plumbing only,
so prepare, every check job and land build the same commit): main's newest migration + 1 per placeholder in slug
order, the lock line appended, the tenant schema's header updated, files the branch changed that name the placeholder
rewritten (never another file); vnext frozen as main's newest version + 1 with its row and its document renamed
(its diff section written again from that version),
merged three ways with any version main froze since the branch's base. The commit stays a merge of main and the
branch (first parent: main), so the GO2 base check and `out_of_order` judge the numbered migration exactly as before.
The merge message lists what was numbered. A placeholder on main itself (it came around the queue) stops every
landing that still carries it as `main-placeholder`, the tag kept; the branch that renames it lands. Refused as
`unnumbered`: a numbered migration the branch adds (only
the rename of main's placeholder passes), a stale placeholder (its slug or its text already landed), a number that
would reach 9999 (the placement upgrade's), a malformed name, half a contract version, a file under `contracts/vnext/`
that is not a contract file, a contract file both changed in the same lines. Self-test: `case_numbering` in `selftest.py`; mutation ids `p1-*` in `tests/mutations.d/queue-numbering.yaml`.

Nothing is commented anywhere. Every decision is written to the run summary and as a row of
`docs/merge-queue.log.md` on the `merge-queue-log` branch (never on main).

## Native queue

GitHub's own merge queue, behind the switch `MQ_NATIVE` (repository variable, `true` = on; ADR 028 "Native queue").
The tag queue stays the fallback and keeps landing everything the native queue cannot.

- **Checks.** `.github/workflows/native-queue.yml` (generated by `gen_workflow.py` from this `config.toml`) runs on a
  `merge_group`: `native.py group` picks the checks the group's diff from main needs (the same always and path
  checks an approval gets), the same check workflows run on GitHub's group commit (a merge group counts as a full
  run in them: database tests and shards), and `queue-gate` decides (`native.py gate`, the tag queue's `decide`).
  The ruleset requires `queue-gate` only. On a pull request `queue-gate` passes at once: the group run decides,
  as the tag queue's merge run does.
- **Placeholders.** Only the tag queue numbers `NEXT_` migrations and contract vnext files (in the merge it
  builds). A group that still has one fails `queue-gate`; `native.py route --head <sha>` sends such a branch to the
  tag queue (about 6 of 80 recent merges).
- **Approve.** `native.py route --head <sha>` with `MQ_NATIVE` set as on GitHub: `tags` = `approve.sh` as before;
  `native` = add the pull request to the queue (GraphQL `enqueuePullRequest`, or "Merge when ready" on the pull
  request page). GitHub batches queued pull requests into groups and rebuilds a group when main moves.

Turning it on (owner; free on a public repository):
1. Ruleset on `main`: "Require merge queue" (merge method merge commit, build concurrency 1, group size 1 to 5,
   wait 5 min, only merge non-failing groups, status check timeout 60 min) and the required check `queue-gate`.
   Bypass list: the queue's GitHub App (`MQ_APP_CLIENT_ID`), so the tag queue can still push.
2. Repository variable `MQ_NATIVE=true`.
3. Prove it: one tier-2 pull request through the native queue; keep the tag queue until 3 groups have landed
   through the native one (orchestrator rule, 4 Dec).

Fallback (any time): `MQ_NATIVE` off and the ruleset's merge-queue rule disabled. Approval tags land through
`merge-queue.yml` exactly as before; nothing in the tag queue depends on the switch.

## Settings

[`config.toml`](config.toml) holds the target branch, tag prefix, short-sha length, attempts, schedule, log branch
and file, commit identity, the path checks and `not_queued` (workflows with push or pull-request triggers the queue
does not run, each with a reason: the self-test fails for such a workflow listed in neither). After changing it, run `python3 tools/merge-queue/gen_workflow.py`:
both queue workflows are generated (Actions has no loop over jobs, so the attempts are written out), and the
self-test fails while they are stale.

## CI on main

Pushes made with `GITHUB_TOKEN` do not start other workflows, so the queue's push to `main` does not run `ci.yml`,
`leaks.yml`, `licences.yml`, `s4-checks.yml`, `s8-metrics.yml` or `infra.yml` on `main` again. That run is not needed: the queue ran the same checks on the very
commit it pushed (same hash, checked by `--expect`), and the push only happens if `main` still equals that commit's
first parent. Pushes to `main` by people still run CI as before.

When the push does start them (the app or `MQ_PUSH_TOKEN` pushes), `ci.yml` and `s4-checks.yml` run only their
`queued` job for a commit that looks like the queue's (committer name and email from `config.toml`, subject
`Merge ... via merge queue`). `queued` does not trust that: it needs two parents (N+1 for `Merge a batch of N`) and the `merge-queue/tested` status
from `github-actions[bot]`, waits up to 2 minutes for it, and fails otherwise, so a copied identity turns main red
(docs/runner.md "Merge-queue commits are not checked twice"). The watchdog's bypass row uses the same definition.
Any workflow run in this repository can set the mark (every job token with `statuses: write` creates statuses as
`github-actions[bot]`, on any sha), including a new workflow file on any pushed branch or in the forged push itself.
So the mark stops a copied identity, an accident or a naive copy, not a deliberate bypass by someone who can push;
that is the known gap (ADR 028).

## Minutes (free quota)

Actions bills each job rounded up to the next minute. From the last ci.yml runs on main (2 min 35 s to 2 min 39 s
warm, 7 min 7 s with a cold cache):

| Part | Billed minutes |
|---|---|
| select + prepare + land | 3 (a batch: the same 3 once, plus about 2 per member for its no-op single entry) |
| ci.yml | 3 (warm cache) to 8 (cold); 1 when the merge changes documents only (tools/ci/README.md) |
| leaks.yml | 1 |
| licences.yml, only when a manifest, lockfile or `deny.toml` changes | +2 to 3 |
| s4-checks.yml, only when `spikes/s4-ui/**`, `packs/**` or the fitness names change | +2 to 3, and about 5 for the console's browser suite (job `console`, in parallel), plus the UI security suite's 13 jobs (about 160 job-minutes, in parallel): the queue always runs them, a pull request only when it changes the suite (tools/ci/README.md, "UI security suite") |
| infra.yml, only when `infra/**` changes (fmt, validate, tflint; no plan) | +1 to 2 |
| **one merge, first attempt** | **about 7 (warm) to 12 (cold)**, up to 18 with both path checks |
| each retry because main moved | prepare + checks + land again |

The fallback run bills one minute even when there is nothing to do (only the `select` job runs; the approval jobs are
skipped). Every 6 hours is 4 runs a day, about **120 minutes a month** of the free plan's 2,000. Every 30 minutes would
be about 1,440. Tag pushes start the queue at once, so the schedule only catches dropped runs (see below).

## Limits, on purpose

- **Which workflow file runs.** A tag push runs the workflow files of the tagged commit (the reviewed branch head),
  so a branch that changes the queue is tested by its own version: the review covers it. A branch created before
  the queue existed has no `merge-queue.yml`; its tag is picked up by the next fallback or dispatched run, which uses main's.
- **Dropped runs.** Actions keeps at most one pending run per concurrency group: a third approval pushed while one
  runs and one waits replaces the waiting one. Its tag stays, and the next fallback (or dispatched) run selects
  every remaining tag: start one by hand (`workflow_dispatch`) rather than wait up to 6 hours.
- **Who can approve.** Anyone who can push a tag can approve, the same people who can push to main today.

## Self-test

```sh
python3 tools/merge-queue/selftest.py        # seconds, no network; also a step of ci.yml
```

A bare repository stands in for GitHub; the script runs the workflow's steps (prepare, build + checks in another
clone, land, with retries) for: a clean branch (lands), a planted failing check (red, not merged), an approval on a
stale sha and a push during the checks (stale, not merged), main moving once (retried, lands) and every time (gives
up, tag kept), a conflict, skipped required checks, batches (a green batch lands as a chain, a red one is halved down to its red member, a skipped or stale one keeps every tag and each member then runs alone, a member that conflicts is left out, main moving), `!` path patterns, reproducible merge hashes and hostile tag
names, and `approve.sh`'s choice of Python (fake interpreters on a PATH of their own). It also checks the workflow
wiring: generated files fresh, every called workflow takes the queue's merge,
queue-only concurrency groups, write access only in land jobs, no `${{ }}` spliced into scripts. The walls are
mutation-checked: `scripts/mutate.sh --only mq-stale-approval,...` (ids `mq-*` in `tests/mutations.d/tool-merge-queue.yaml`).
