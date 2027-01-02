# Findings: kgap/archive-split (the merge run's two test builds side by side)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-archive-split-1 | In merge run 53120595834 (1 Jan), `test` built the default-features archive, then the `--all-features` one, then both doctests, in one 7.9-minute step. All 14 shards waited for it. The two builds do not need each other. | Builds that do not depend on each other run in their own jobs, side by side, when everything after them waits for both; each job restores the same cache and only one saves it. | `tools/ci/selftest.py` "archive default/all: builds", "`test` builds the default archive and `test-archive-all` the --all-features one", "the shards download both archives", "test-archive-all: ... does not save the cache"; mutations `ci-archive-split-one`, `ci-archive-split-jobs`, `ci-archive-split-download` | 028 | proposed |
