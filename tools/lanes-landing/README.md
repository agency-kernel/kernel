# Lanes landing

Lanes are coding sessions that push branches to a private transport repository. Until now an orchestrator session
moved each reviewed branch to this repository by hand: it squashed the branch, pushed it as the bot, opened the pull
request and pushed the approval tag. `land.py` does that step in a scheduled workflow, so a reviewed branch lands
without an orchestrator turn. The kernel merge queue (`tools/merge-queue/README.md`) still tests and lands every
change; this tool only feeds it.

## Where approvals come from

The same files the orchestrator's own landing loop reads, on two branches of transport (`config.toml`), so both pick
the same branches in the same order. `inbox.py` reads them; it is pure text work with no git in it.

| File | What it gives |
|---|---|
| `inbox/<reviewer>.md` on `inbox_ref` | `VERDICT <branch> <sha>: APPROVE (tier N, ...)` or `CHANGES NEEDED`, under a `## ... 29 Dec 10:54Z` heading. Only a reviewer's own inbox counts (`reviewers`), never the copy in a lane's |
| `inbox/<lane>.md` | the `Title:` line of the lane's `NEW` block for that branch and commit; the lane's own word not to land it ("do not land `<branch>`"), lifted by its later `NEW` for the branch |
| `priority-branches.txt` on `holds_ref` | landing blockers: first in order, and they do not wait for a place |
| `port-failed-parked.txt` | `<branch> <sha> <why>`: never this commit; a new head is not held |
| `queue-exclude.txt` | `<branch> * <why>`: no head and no number of this branch (`x-25` holds `x-26`). A line with a commit concerns the queue's tag only |
| `review-queue.json` | the heads in review: an approved branch that contains one waits (`stacked`), as it does for a refused one |

A CHANGES NEEDED is read anywhere on its line; inside a sentence it counts for the commit it names. An APPROVE counts only at
the start of a line. The newest verdict of a branch counts. When that is an approval of an older commit, the approval of the head itself
counts instead, unless the branch was refused at or after it. A missing or unreadable file stops the run: without its
holds nothing may land.

## How a branch lands

1. The lane pushes `<lane>/<topic>` to transport and posts it for review; a reviewer lane posts its verdict.
2. `.github/workflows/lanes-landing.yml` runs every 10 minutes, and on dispatch. For each approved branch, blockers
   first, then the oldest approval, it checks the gates below. Then it builds **one** commit on kernel main: the tree of
   main merged with the branch, author and committer `agency-kernel-bot[bot]`, the lane's `Co-Authored-By` lines,
   session links dropped. It pushes that commit as `<branch>` and opens the pull request ("Ported from lane head ...",
   the line the orchestrator's loop looks for).
3. A later run finds that pull request's own checks green and pushes `approved/<branch>/<ported sha12>`. A hold posted
   in between still stops it.
4. The kernel merge queue runs its checks on that approval and lands it, or deletes the tag with its outcome.

## Gates

The next run decides again, so a fix (a new approval, a removed hold) is picked up without any other step.

| Outcome | Why |
|---|---|
| `invalid` | not a branch name the landing accepts |
| `landed` / `merged` | the merge queue merged this branch / main already has the change |
| `old` | approved more than `max_age_hours` ago |
| `stale` | the branch moved after the approval |
| `self-review` / `no-lane` | the reviewer's own branch / no lane's inbox owns it |
| `held` | the lane asked not to land it, or the orchestrator holds or parks it |
| `stacked` | it contains a branch that is in review or refused |
| `tier` | the tier is not in `tiers`, or the verdict names none |
| `conflict` | the branch does not merge cleanly into kernel main |
| `protected` | the change touches `protected` paths: workflows, hooks, the queue, the leak check, lane tools, this tool, and every file a required check takes its verdict from (`tools/ci`, `deny.toml`, licences, regen, contract, the mutation runner). The queue's checks run them from the merge commit, so a branch could switch its own checks off. The orchestrator lands those |
| `draft` | its pull request is a draft: someone holds it. Nothing is pushed until it is ready again |
| `checks` / `red` | the pull request's own checks still run (or none has started) / one failed: its lane's turn |
| `already` | its approval tag is on the kernel. The port itself is recognised whoever made it: the bot's one commit whose tree is its parent merged with the approved commit |
| `returned` | the queue refused this very commit (`red`, `conflict`, `unnumbered` in its log): it waits for a new approval |
| `closed` | its pull request was closed without merging: it waits for a new approval |
| `foreign` | a kernel branch of that name exists and the bot did not write it: never overwritten |
| `full` | `max_open` pull requests use the runners. A red one, one that conflicts with main, a draft and up to `green_free` green ones take no place; a landing blocker does not wait |
| `leak` | the leak check refuses the ported commit's added lines, its message or the branch name |
| `ported` / `would-port` | pushed / everything passed, but the switch is off |
| `approved` / `would-approve` | the approval tag is pushed / would be |

Not done here, still the orchestrator's loop: refreshing a branch whose generated files or contract are older than main
(`conflict` here), and telling the lane.

## What the public log shows

This repository is public and transport is not. The log and the run summary name only a branch that is ported or would
be, with its title: what its pull request shows. Every other branch is a number in a count, and an error shows only its
kind. `--details FILE` writes each branch with its reason, for a run on a machine of ours:

```sh
python3 tools/lanes-landing/land.py run --transport <transport url> --kernel <kernel url> --repo "$(mktemp -d)" \
  --details details.jsonl
```

That run pushes nothing. Its branches, in order, are the ones the orchestrator's loop would take.

## Kill switch

The repository variable `LANES_LANDING`. `on` lands. `dry` runs the same round on GitHub and pushes nothing: look at its
log before the first `on`. Unset or anything else, the job is skipped and spends no minutes. `land.py` also pushes only when it is given `--live` **and** sees `LANES_LANDING=on`, so a dispatched run
of a changed workflow cannot push by accident. To stop landing, delete the variable.

## Two landers, one at a time

This workflow lands first; the orchestrator's loop on our machine is the spare. A live run takes a lease before it reads
anything, takes it again before each port and gives it back at the end. The lease is one ref of this repository
(`lease_ref`), moved only from the value that was read, so git refuses one of two that take it at once. It holds a name
(a plain one: anyone can read it) and two times: until when the round lasts, and when the first lander last ended one well.

- `first_lander` (`github`) takes it whenever no other run is under way.
- A spare takes it for everything only when the first lander ended no round well for `spare_after_minutes` (30), or never
  did. A round that fails is no sign of life. When the first one is back, it takes over as soon as the spare's round ends.
- With `--rest` a spare takes it between two rounds, without that wait, and then lands only what the first lander leaves
  to it: the outcomes `tier`, `protected`, `conflict` and `foreign` of a dry run with `--details`.
- A dry run takes nothing, so it can run beside the loop.

The spare asks before each round and before each port, and gives it back after the round:

```sh
python3 tools/lanes-landing/land.py take --holder <name> --kernel <kernel url> --repo <git dir>          # 0: yours; 3: not
python3 tools/lanes-landing/land.py take --rest --holder <name> --kernel <kernel url> --repo <git dir>   # what it leaves
python3 tools/lanes-landing/land.py release --holder <name> --kernel <kernel url> --repo <git dir>
```

Any other exit status means the lease could not be read: land nothing.

## Owner setup (once)

- The workflow asks the kernel token for Contents and Pull requests only, whatever the installation allows: to read in a `dry`
  run, to write when `LANES_LANDING` is `on`.
- The bot app (the one that pushes here today) is installed on this repository with Contents and Pull requests
  write (no Workflows: protected paths never land this way), and on the transport repository with Contents read
  only.
- Repository secret `LANDING_APP_KEY` (the app's private key). Variables `LANDING_APP_CLIENT_ID`,
  `LANES_TRANSPORT_REPO` (the transport repository's name, same owner), then `LANES_LANDING=on`.

## Why it runs here and not in transport

Transport is a private repository on the free plan, so it has no environments and no rulesets. A repository secret
there would reach any workflow a lane pushes on any branch, before any review. Here the key reaches only main's copy
of this workflow (schedule and dispatch run the default branch's file), which only reviewed, bot-pushed code
changes. The workflow is public, so its minutes are free. It also stays inert in the transport mirror: Actions is
off there, and the variable is unset.

## Trust limits

Every lane pushes to transport with the same credential, so transport cannot tell lanes apart: a verdict is a
declaration, not a proof. That is why `tiers` is `[2, 3]`: tier 1 lands through the orchestrator until the owner
accepts the declaration for it too. The gates stop mistakes (a lane approving itself, a stale commit, a held branch),
not a hostile lane. What a hostile approval could still reach is bounded: protected paths never
land this way, the leak check runs, and the kernel merge queue runs every check before main moves.

## Self-test

```sh
python3 tools/lanes-landing/selftest.py     # seconds, local bare repositories, no network; also a step of ci.yml
```

Every gate gets a planted verdict that must be refused with its own outcome while nothing reaches the kernel
repository. The self-test also proves a clean approval's port (one commit on main, the bot identity, the merged tree,
the annotated kernel tag), the second run's `already`, a re-port after a new approval, the other lander's port, the
order and the in-flight cap, the lease, the switch (unset, `off`, `ON`, `true` stay dry runs), that the log names no branch it does
not port, and the workflow's walls (schedule and dispatch only, main only, read-only `GITHUB_TOKEN`, nothing spliced
into scripts). Mutations: ids `ll-*` in `tests/mutations.d/tool-lanes-landing.yaml`.
