# Findings: orch/test-shard-timeout (merge-run shard limit 20 minutes)

| id | Finding | Rule | Check | ADR | State |
|---|---|---|---|---|---|
| shardtime-1 | On 28 Dec shard 12 of 14 of merge run 52395801072 hit its 15-minute limit after 158 of 182 tests, none failed; the batch of two was split and tested again. Shards took 12 to 14 minutes, and 14 is the most shards the runner slots allow | Past the shard count's ceiling, raise `test-shard`'s limit to 20 minutes instead of adding shards; past 17 minutes, deal the slow tests out by measured time | read by hand from merge-run job times (none automatic yet) | 028 | partial |
