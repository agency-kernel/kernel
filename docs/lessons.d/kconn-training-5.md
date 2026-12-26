# Findings: kconn/training-5

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-training-platform part 5 (ADR 044). Mutations in `tests/mutations.d/adapter-training.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| train-5 | The first run noted a reminder on the record and sent nothing: the reminders' principal had no right to see a person | A new automation on an entity is tested to the message in the outbox, not to the write that triggers it | `who_has_not_finished_is_reminded_and_not_for_ever` counts the deliveries | 044 | review |
