# Findings: kconn/training-3

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-training-platform part 3 (ADR 044). Mutations in `tests/mutations.d/adapter-training.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| train-3 | The setting could name a step of any journey, and a guardian's journey has a step with the same name as a tutor's: locked for a training they can never take, a guardian would never be validated | A lock that waits for something applies only to the people who can get it done | `only_the_people_who_are_trained_wait`; mutation `training-step-only-the-trained` | 044 | review |
