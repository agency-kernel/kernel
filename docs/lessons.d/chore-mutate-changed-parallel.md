# Findings: chore/mutate-changed-parallel

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mutpar-1 | A branch that touched one wall still ran every mutation entry (202), one at a time in a single scratch copy, so a mutation run cost far more than the change it checked | A mutation run for a branch covers the entries whose wall file the branch changed and uses the runner's job slots: `mutate.sh --changed origin/main --jobs 2`. Parallel jobs never share a scratch copy or a cargo target dir, or one job's mutant would be another's baseline | `tests/mutate-selftest/run.sh`: a fixture repository with three entries on two files (changing one file lists and runs only its entries, an unknown base exits 2, nothing changed exits 0), and `--jobs` 1, 2, 3 and the default report the same results and exit code as serial. Fails with a broken `--changed` filter (lists all entries) or a worker that skips its last entry ("ran 8 of 9") | - | enforced |
