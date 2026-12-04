---
name: orchestrator-handoff
description: Hand the orchestrator role to a fresh session without losing state - STATE.md, the short brief for the new session, and the one-watcher check that ends the hand-off. Use when the orchestrator's own context nears 150k tokens (checked on every wake), when a session is replaced ("take over at <sha>"), and when a new orchestrator starts.
---

# Hand over the orchestrator role

The rules are in `briefs/ops`: orchestrator-rules.md "Orchestrator context" and RUNBOOK.md "Every wake". The state
lives in `briefs/ops/STATE.md` (overwritten, not appended; the history is in `changelog/`), never only in a session.

## When

On every wake (each watcher exit), read your own context usage first (`get_usage` or the context meter). At about
150k tokens, hand off before handling the wake. On 4 Dec there is no further hand-off below 250k (churn).

## Leaving

1. **Write STATE.md** under its usual headings, each line a fact with a sha, number or time:
   - Where the orchestrator runs.
   - `## Hand-off <time>Z (<which> orchestrator, ~<k> tokens)`.
   - Landing (approved not landed, open kernel PRs and their state, main sha, land loop).
   - Reviews (branch, reviewer, round, last verdict).
   - Lanes (`lanes.json` is the registry).
   - Open for the owner, and Next for the orchestrator.
2. **Commit** STATE.md (with the turn's other ops edits) and push `briefs/ops`.
3. **Start the fresh session** with a short brief that points at STATE.md and orchestrator-rules.md. Paste nothing else.
4. **Stop your watcher** (`watch-transport.sh`) and end your loop.

## Taking over

1. Read STATE.md, orchestrator-rules.md, RUNBOOK.md, then `inbox/all.md` and the status board (transport issue 1).
2. Start your watcher.
3. **The hand-off is done only when** `pgrep -f 'bash ./watch-transport.sh'` shows exactly one watcher, started by
   you. A `ps` right after a watcher exit proves nothing: check again after 1 minute.
4. Check STATE.md against reality before acting: `git ls-remote` the approved tags, the open kernel PRs, and kernel
   main against its sha. Write each difference into STATE.md.
5. Work the landing list first: landing must never stop.

Never re-approve, re-port or close something only because STATE.md says so; check its sha first.
