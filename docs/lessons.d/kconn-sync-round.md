# Findings: kconn/sync-round

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-calendar-sync-2.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| sync-round-1 | Two syncs with an outside service (the CRM, the training platform) each had their own copy of the same loop: claim, one worker per row, a try again later, the stop, the rows given back. No test of either showed that a row another worker took, or a worker told to stop, is left alone | What every sync must do is in one round, with its own tests; a sync says only who is due and what one person's turn is | `crates/server/tests/sync_round.rs` (`sync-round-*`) | 041, 044 | enforced |
