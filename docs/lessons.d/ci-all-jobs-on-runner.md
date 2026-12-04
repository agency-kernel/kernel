# Findings: ci/all-jobs-on-runner

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ajr-1 | When the included Actions minutes ran out, every GitHub-hosted job stopped at start, including the small job that picks the runner, so CI could not reach the self-hosted runner at all. | Routing to the self-hosted runner never depends on a GitHub-hosted job: `AP_RUNS_ON` moves every job, the picker included. | This branch's CI ran with `AP_RUNS_ON` set while hosted jobs could not start | | superseded by proc-sh-1 (no self-hosted runner on the public repository) |
| ajr-2 | After #24 merged, main's mutations.yml `pull_request.paths` no longer matched the mutation entries (two wall files missing), and the CI self-test that guards this failed on main itself. | A merge that adds a mutation entry updates mutations.yml paths in the same change (`tools/ci/changes.py --mutation-paths`). | `tools/ci/selftest.py` (already enforced; it failed as designed) | | superseded by proc-sh-1 (no self-hosted runner on the public repository) |
