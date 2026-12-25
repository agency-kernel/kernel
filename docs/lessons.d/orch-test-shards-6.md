# Findings: orch/test-shards-6 (the merge run's tests in 6 shards)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| shards-1 | On 25 Dec shard 2 of 4 of a merge run hit its 15 minute limit with no failed test (run 51797650572), so the batch fell apart and its approvals landed one by one. Shards were sized at about 2 minutes on 4 Dec and had grown to 7.5 to 14.9 | Size the shards from their measured times: when the longest passes 12 minutes, add shards, do not raise the limit | `selftest.py` keeps the matrix and the count in step (mutation `ci-nextest-shard-count`); the 12 minutes are read by hand | 028 | partial |
