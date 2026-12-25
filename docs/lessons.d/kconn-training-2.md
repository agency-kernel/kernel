# Findings: kconn/training-2

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-training-platform part 2 (ADR 044). Mutations in `tests/mutations.d/adapter-training.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| train-2 | The first draft enrolled every tutor of the agency, so switching it on would have made the platform write to people who have taught for years | A switch that starts writing to people says who is left out, and the ones who are past the step are, unless the agency asks for them | `people_taken_on_already_are_enrolled_only_when_the_agency_asks`; mutation `training-settled-left-alone` | 044 | review |
