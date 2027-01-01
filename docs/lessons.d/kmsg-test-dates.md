Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| tdate-1 | A test wrote 1 January 2027 as the end of a lease, meaning "not over yet": on that day it turned red on main and stopped every batch | A lease or a next try that must not be over is 2100, or counts from `now()` | `a_lease_in_a_test_never_ends_by_itself`; mutation `tdate-lease` | 018 | enforced |
| tdate-2 | A test on sessions of January 2027, by a clock it sets itself, moved one of them to "30 days ago" by the database's clock: from 7 to 15 February that day holds its other sessions, and it would have turned red for a week. Another gave a session it then moves the date 30 November 2027 | A test that sets its own clock writes every day of its records as a date, a past one too, and never counts back from `now()`; one without a clock of its own writes the future as 2100 | The suite run with the clock of programs and database 40 days and a year ahead, by hand; no scan, for `now()` is right wherever the test does not set a clock | 018 | enforced by review |
