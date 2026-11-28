# Findings: ci/cancel-closed-pr-runs

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ci-cancel-1 | After a pull request was merged, 5 of its queued and running workflow runs still held slots on the self-hosted runner: the concurrency groups (`refs/pull/N/merge`) only cancel on a new push | A closed pull request's runs are cancelled by `pr-closed.yml` (token `actions: write` only, fork pull requests skipped, values passed by env) | `tools/merge-queue/selftest.py` checks the workflow's trigger, permissions, runner pattern, timeout, fork guard and that no `run:` splices `${{ }}`; the planted `${{ github.head_ref }}` case must be reported | | enforced |
