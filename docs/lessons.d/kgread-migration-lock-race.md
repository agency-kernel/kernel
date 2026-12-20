# Findings: kgread/migration-lock-race

Same columns as [lessons.md](../lessons.md). Found while a lane's pull request was red in `tools/regen.sh --check`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-migration-lock-race-1 | `tools/regen.sh --check` failed about 4% of runs (8 of 200 on main) with "the base's lines must stay the first lines": in write mode `migrations_lock_is_current` truncated and rewrote `migrations.lock` while `landed_migrations_are_unchanged_against_the_base` read it on another test thread, and saw an empty lock | A test that writes a generated file another test reads writes only a change, and through a temporary file and a rename, never a truncate in place | `KERNEL_WRITE_GENERATED=1 cargo test -p kernel --lib tests::migration_lock::` 200 times in a row: 0 failures (8 before) | - | enforced |
