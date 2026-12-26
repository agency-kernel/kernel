# Findings: kconn/training-4

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-training-platform part 4 (ADR 044). Mutations in `tests/mutations.d/adapter-training.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| train-4 | A coordinator who also teaches has a record of their own, and may edit it as staff: they could have recorded their own training | Whoever confirms something for others is refused on their own record, also when their role may edit it | `a_certificate_checked_by_staff_opens_the_step`; mutation `training-by-hand-not-ones-own` | 044 | review |
| train-4b | The same coordinator, acting for a colleague, was no longer seen as the person and could record their own training | "Not about oneself" compares the record with the caller and with whom they act for; "by oneself" asks that they act for nobody | `nobody_records_their_own_training_through_a_colleague`; mutations `training-by-hand-not-through-a-colleague`, `training-by-hand-not-the-colleagues` | 044 | review |
