# Findings: kgap/period-spans

Same columns as [lessons.md](../lessons.md). Lane K-GAP, f-stats-period part A.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-period-spans | A dashboard compares this month with last month, the last three months with the three before, this year with last year; the filter's relative spans had no year, no rolling three months and no "one period earlier", so every client would have computed the edges itself (and the week start and time zone with them). | Calendar edges are the server's: a `relative` term names the span and how many periods back (`back`, up to the declared `records.filter_max_back`, calendar spans only), and the kernel turns it into local days in the tenant's zone. | `crates/kernel/src/tests/filters.rs::calendar_spans_and_the_periods_before_them`, `the_contract_refuses_what_it_does_not_declare`; mutations kgap-period-back-max, -back-calendar-only, -three-months-back | - | enforced |
