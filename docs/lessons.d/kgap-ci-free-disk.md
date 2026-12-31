# Findings: kgap/ci-free-disk (orch #196, merge-queue test job out of disk)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-ci-free-disk-1 | The merge run's `test` job failed twice on 31 Dec with "No space left on device": the hosted runner's disk held the build, two nextest archives and the `all.tar.zst` extraction, beside toolsets no job uses. | A job that extracts a test archive on a hosted runner frees the disk first (`tools/ci/free-disk.sh`), and logs the free space so the next shortage shows its size. | `tools/ci/selftest.py` "frees the disk before nextest" for `test` and `test-shard` | 028 | proposed |
