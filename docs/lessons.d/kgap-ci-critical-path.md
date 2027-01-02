# Findings: kgap/ci-critical-path (the merge run's shards start sooner)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-ci-cp-1 | In merge run 53120595834 (1 Jan) the shards started 23 minutes into `test`. 6.4 of those were the generated-files check and the cache save, after the archives were uploaded. The shards waited for them because a job ends only after its last step. Each shard also spent 1.4 to 3.0 minutes freeing disk before its download. | What the shards do not read leaves the job they wait for: on the merge run, `regen --check` and the cache save run in `test-regen`, beside `test`. The disk is freed in the background while the step before the archives runs. | `tools/ci/selftest.py` "test-regen", "leaves both to test-regen", "starts freeing the disk ... waits for it before nextest", "free-disk.sh start, then wait"; mutations `ci-regen-off-merge-run`, `ci-free-disk-wait`, `ci-free-disk-status` | 028 | proposed |
