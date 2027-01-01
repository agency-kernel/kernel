# Findings: merge-run shard limit 30 minutes (kgap/ci-shard-time)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-ci-shard-time-1 | On 1 Jan merge run 53097471729 lost a `test-shard` job to its 20-minute limit twice (shard 10, then shard 6), no test failed; each timeout cost a bisect round and nothing landed for over an hour. `--partition hash` deals tests out by name, so the slow ones can gather in one shard as the suite grows. | A shard timeout with no failed test is a limit fault, never a branch's: raise the limit by a stated margin as a stopgap and name the point (a shard past 25 minutes, or a second timeout) where the split by measured time is due. | read by hand from merge-run job times (none automatic yet; shardtime-1) | | partial |
