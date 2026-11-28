# Findings: ci/nightly-shards

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| shard-1 | The first nightly (28 Nov) ran every CI mutation entry serially on one slot and hit the 60-min timeout | The nightly mutation run is 4 parallel shards (entry position mod 4), each with its own database and a 60-min timeout | `tools/ci/selftest.py` "wiring": both mutate twins carry the 4-shard matrix and the pick step splits by `% 4` into `--only` | 028 | enforced |
| shard-2 | The same run's report failed with `gh: command not found`: the runner image has no GitHub CLI, so no nightly-red issue was opened | Workflow steps talk to GitHub through the REST API with the job token (curl), never the gh CLI | "wiring": the report job uses curl with `issues: write` and no `gh` call (a planted `gh issue comment` fails it) | 028 | enforced |
