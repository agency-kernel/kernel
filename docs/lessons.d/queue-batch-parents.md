# Findings: proc/queue-batch-parents

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| qbp-1 | Main went red twice on 22 Dec (94a6bc33, a batch of 2; 6b21c45e, a batch of 3) although the queue had tested both and set `merge-queue/tested`: the `queued` gate of ci.yml and s4-checks.yml, and the watchdog's `by_queue`, required exactly two parents, but `queue.py` builds a batch merge with the target plus one parent per member (N+1). Every batch landing raised a false red-main alert, and the watchdog would have listed it as a bypass | A queue commit has 2 parents, or N+1 when its subject is `Merge a batch of N via merge queue:` (N >= 1); any other count still fails, and the `merge-queue/tested` status is still required | `tools/ci/selftest.py` `queued_script_case` (a batch of 3 with 4 parents passes; a single merge with 4 parents, a batch of 3 with 3 parents and a batch of 0 fail), `tools/watchdog/test_watchdog.py` `test_queue_identity_needs_every_field` (a batch of 2 needs 3 parents) | 028 | enforced |
