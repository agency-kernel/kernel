# Findings: kconn/training-1

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-training-platform part 1 (ADR 044). Mutations in `tests/mutations.d/adapter-training.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| train-1 | Adding a person to the group of their new mode alone would leave them in the old one, with two courses to finish | An enrolment says the whole of it: the groups to join, and the agency's others to leave. A group the agency did not name is left alone | `each_mode_has_its_group_and_each_agency_its_platform`; mutation `training-left-group` | 044 | review |
