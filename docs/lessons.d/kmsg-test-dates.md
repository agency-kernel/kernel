Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| tdate-1 | A test wrote 1 January 2027 as the end of a lease, meaning "not over yet": on that day it turned red on main and stopped every batch | A lease or a next try that must not be over is 2100, or counts from `now()` | `a_lease_in_a_test_never_ends_by_itself`; mutation `tdate-lease` | 018 | enforced |
