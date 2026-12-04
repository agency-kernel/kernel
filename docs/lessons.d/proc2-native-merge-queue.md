# Findings: proc2/native-merge-queue

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| proc2-nmq-1 | The native merge queue could replace tag batching once the repository was public, but a ruleset's required checks cannot depend on paths (s4, licences and infra run only on their paths), and only the tag queue numbers placeholders | The native queue runs the tag queue's own checks from the same config on each merge group, through one generated workflow whose single job `queue-gate` is the required check; a group with a placeholder fails it and such branches route to the tag queue; the switch MQ_NATIVE leaves the tag queue as the fallback | `tools/merge-queue/selftest.py` "native queue" (group checks per path, placeholder refusal, gate on failed, skipped, missing and always-check cases, routing with the switch off and on) and "native queue workflow" (generated wiring; ci.yml treats a merge group as a full run); `tools/ci/selftest.py` concurrency: one group per group commit, never cancelled. Mutations `nmq-*` | 028 | enforced |
