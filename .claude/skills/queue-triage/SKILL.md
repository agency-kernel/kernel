---
name: queue-triage
description: Triage a failed merge-queue run - tell a branch fault from a CI fault, find the red member of a failed batch, send it back to its lane and get the rest landed. Use when the orchestrator or the watchdog reports a queue failure, a PR "failed in the merge queue", or approved tags stop landing.
---

# Triage a queue failure

The queue (tools/merge-queue/README.md) already does the mechanical part. A red batch keeps every
tag and ends its run; the next runs take it by halves: a green half lands, a red one ends its run and is halved again,
down to the one red branch, which gets a `red` row and loses its tag. Triage decides what the failure means and who acts.

1. **Find the run and its rows.**
   - The run summary names each outcome; the log branch has one row per decision:
     `git fetch kernel merge-queue-log && git show kernel/merge-queue-log:docs/merge-queue.log.md | tail -20`
     (the log branch is on kernel, not on transport).
   - Read the outcome first: `red`, `batch-red`, `stale`, `main-moved`, `gave-up`, `incomplete`, `conflict`.
2. **Branch fault or CI fault?** Open the failing job's log and name the failing test or step.
   - CI fault: the same test fails for unrelated branches, in a part they do not touch, or a job dies in setup
     (runner, download, path). Example: every shard failing in startup.rs in 4 Dec, whatever the branch.
     Post one NOTICE in `inbox/all.md` ("not your branch, change nothing"), give the fix to the lane that owns CI,
     and re-approve the affected heads once it lands.
   - Branch fault: the failure is in what the branch changes, or only appears merged with the current main.
3. **A failed batch.** The runs that follow it halve it down to the red member; no bisecting by hand.
   - If no run follows (see "Dropped runs" in the README), dispatch `merge-queue.yml` once per step: a dispatch with no
     input takes the first half, then the second, and stops at the red one.
   - A member that is green alone but red in the batch conflicts with another member. Send it back with the other
     member's name.
4. **Send back** a red branch: post in the lane's inbox. Give the run URL, the failing test with its message, the
   main sha it was merged with, and "fix on a new push". Delete nothing: the queue already removed the red tag.
5. **Land the rest.** Green members of a failed batch need nothing: they land with their half, or as one batch once the red
   one is out.
   - `stale`: the branch moved after approval, so review the new head, then approve that head again.
   - `gave-up` and `main-moved`: the tag stays. Dispatch the queue when main is quiet.
6. **Record** a new kind of failure as a lesson row in `docs/lessons.d/<branch-slug>.md`, with the check that would
   have caught it before the queue.

Never push to main by hand and never use the merge button to get past a red queue: the watchdog lists every commit
that reaches main without the queue.
