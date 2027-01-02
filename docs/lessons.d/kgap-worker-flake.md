# Findings: kgap/worker-flake (a drain test raced its own round's start)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-worker-flake-1 | Queue run 53214529194 (2 Jan) went red on `worker::tests::a_round_in_progress_is_told_to_stop_and_finishes_within_the_grace` with a batch that did not touch the worker. The test sent its shutdown signal 50 ms after the start and assumed the round had started by then. On a loaded runner it had not: the stop came first. | A test that acts on something running waits for a signal from that thing (a `Notify` the fake fires when it starts), never for a fixed time. | The two drain tests start their round 100 ms late and wait for it; mutations `kgap-worker-stop-waits-for-start` and `kgap-worker-cutoff-waits-for-start` put the 50 ms timer back and are caught | — | proposed |
