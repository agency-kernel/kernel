# CI change gate

`changes.py` tells a CI run what it must build from the files the run's merge changes. It is used by:

- `ci.yml` (an always check of the merge queue): when every changed file is a document no check reads, the toolchain,
  fmt, clippy, tests and pack checks are skipped **step by step**: the job still runs its seconds-long self-tests and
  ends green, so the check always reports (no pending check for a merge queue or branch protection). Every other
  change, every push and every dispatch builds everything.
- Smoke gate (ADR 028): on a pull request the tests run without the database (database tests skip themselves); the
  queue's merge run keeps it. No mutation runs on a pull request.
- `nightly.yml` on main, nightly and on demand: the full suite with Postgres and every CI mutation entry, one summary
  artifact, and one `nightly-red` issue while anything is red.

When it skips: only when the run tests a merge (a pull request's merge ref, or the queue's merge commit with
`--base` = its first parent), the diff against that first parent can be read, it is not empty, and every file matches
`DOCS_ONLY` and none of `DOCS_READ_BY_CHECKS` (the lesson and guard tables, which `crates/fitness` reads). Anything
unsure builds everything. The leak check (`leaks.yml`) still scans every file of every change.

Other slow workflows are gated by their own `on.*.paths` (`s4-checks`, `s8-metrics`, `licences`, `infra`); the merge
queue reads those same `on.push.paths` to decide whether a merge needs them. A change to any workflow or action runs
all of them.

```sh
python3 tools/ci/selftest.py                      # planted diffs, wiring, cache prune (seconds; a ci.yml step)
python3 tools/ci/changes.py --mutation-paths      # the paths list for mutations.yml after adding a mutation
```

`concurrency.py` evaluates each workflow's `concurrency` group for a push to main (one group, newest pending run only,
never cancelled), a pull request (cancelled by a newer push) and a merge-queue run (one group per merge commit); the
self-test runs it on every workflow and on planted violations (docs/runner.md, "Main runs, newest only").

`.github/actions/rust-cache` caches the cargo registry, git checkouts and dependency builds (`actions/cache`, keyed
on job, rustc version and `Cargo.lock`); before saving it prunes the workspace's own crates from `target`.
