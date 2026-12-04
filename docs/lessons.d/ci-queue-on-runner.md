# Findings: ci/queue-on-runner

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mq-runner-1 | On 27 Nov the merge queue's first run stopped at its `select` job: the queue jobs were pinned to GitHub-hosted runners and the hosted minutes were used up, so no approval could land and merges went by hand | Every queue job follows `AP_RUNS_ON`, like every other job (lesson ajr-1) | `tools/merge-queue/selftest.py`: every job of `merge-queue.yml` and `merge-queue-approval.yml` follows `AP_RUNS_ON`; on the previous workflows it reports prepare-1..3 and land-1..3 | 028 | superseded by proc-sh-1 (no self-hosted runner on the public repository) |
