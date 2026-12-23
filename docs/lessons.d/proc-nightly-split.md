# Findings: proc/nightly-split

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| nsplit-1 | The nightly hit its mutation timeout again (shard-1 fixed it on 28 Nov): 23 runs, none green. The registry grew to 1729 CI entries at about 40 s each (each built the tree twice, not incrementally), about 20 h of machine time for 4 h of shards, so two thirds of the entries were never run | Shards are cut by cost from the registry, never by a fixed stride; an entry costs one incremental rebuild, and its baseline is shared by every entry with the same command | `tests/mutate-selftest/run.sh` (baselines run once per command; `--shard` parts run every entry), `tools/ci/selftest.py` "wiring" (the nightly's shards are 0 to N-1 of N, at most 4 at a time, and hold every CI entry once) | 028 | enforced |
| nsplit-2 | Entries nobody had ever run hid a missing step: 127 of them start Playwright's browser on compiled documents, and the job installed no browser and compiled nothing | A job that runs the registry installs what the registry's commands need | `tools/ci/selftest.py` "wiring": the mutate job installs the browser and builds the documents and renderers | 028 | enforced |
| nsplit-3 | Spike S8 stopped compiling and drifted from the kernel (a new caller attribute, a new column type, a migration it did not run) while its only check was a nightly that was always red | S8 installs the kernel's whole migration list, and its fingerprint probes every caller set | S8 `rules_on_units_and_pairs_are_fingerprinted`, `party_fields_cover_every_party_reference`; the `s8` job | 025 | enforced |
