# Findings: bos/ci-shards-10 (the merge run's tests in 10 shards)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| shards10-1 | On 26 Dec shard 6 of 6 of merge run 51959900487 hit its 15-minute limit at 325 of 328 tests with none failed; the run before had 14:01 and 13:12. Six shards were sized on 25 Dec and passed 12 minutes within a day | The rule of shards-1 again: past 12 minutes, add shards, keep the limit. A hash partition cannot split one slow test: that test is the floor of its shard | `selftest.py` keeps the matrix and the count in step (mutation `ci-nextest-shard-count`, now on 10); the 12 minutes are still read by hand | 028 | partial |
