# Findings: ci/test-shards-14 (the merge run's tests in 14 shards)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| shards14-1 | On 27 Dec shard 4 of 10 of merge run 52096524713 hit its 15-minute limit with no failed test; its batch of two was tested again one by one, and shard 4 then took 14:00. Ten shards were sized the day before | The rule of shards-1 again: past 12 minutes, add shards, keep the limit. This is the last step by count: 14 shards and the nightly's 4 take 18 of the 20 runner slots, so the next one deals the slow tests out by measured time | `selftest.py` keeps the matrix and the count in step (mutation `ci-nextest-shard-count`, now on 14); the 12 minutes are still read by hand | 028 | partial |
