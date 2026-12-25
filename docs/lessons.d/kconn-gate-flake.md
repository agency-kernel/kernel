# Findings: kconn/gate-flake

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-connection-gate-test-flake.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| gate-1 | A test held a lock, slept 500 ms for the dispatcher to reach it, then switched the connection off. On a busy machine the dispatcher had not started, and a merge run went red | A test that needs another task to be waiting on a lock asks the database until it is, never sleeps | `waiting_on_locks` in `crates/kernel/src/tests/settings.rs` | 037 | review |
