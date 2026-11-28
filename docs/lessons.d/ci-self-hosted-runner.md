# Findings: ci/self-hosted-runner

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| shr-1 | A job that declares `services:` failed at set-up on the self-hosted runner ("docker: command not found"), even with an empty image: a services block needs a container engine. | A job meant for the self-hosted runner declares no `services:`; it uses the per-job database sidecar (docs/runner.md). Hosted and self-hosted variants share one step list (YAML anchor), so they cannot drift. | `tools/ci/selftest.py` reads `jobs.check.steps`, which is the shared list; CI on this branch ran both paths | | enforced |
| shr-2 | The merge-queue self-test required every job of a queued workflow to check out the queue's merge commit, so a job that reads no code (`select`) could not exist. | Every job that checks out code checks out the queue's merge commit; a job with no checkout reads no code. | `tools/merge-queue/selftest.py` "every job … that checks out code …": a planted rename of the merge step in ci.yml fails it | | enforced |
| shr-3 | The runner image lacked tools the hosted image has (`rsync`, used by `mutate.sh`), and the job-slot hook opened the lock files for writing, which the runner's user may not do, so it waited forever. | The runner image carries the tools the CI scripts call. The slot hook opens the locks read-only (flock works on any fd) and fails the job after 20 minutes. | This branch's CI run on the runner (mutate self-test, slot taken: `AP_SLOT` set in the job env) | | enforced |
