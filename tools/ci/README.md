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

## Tests in shards

The queue's merge run builds the tests once and runs them in 4 shards (`nextest.sh`, cargo-nextest at a pinned
release, checked against its sha256):

1. `ci.yml` `test` builds two nextest archives, default features (the only build without testkit, so production
   sign-in) and `--all-features`, and runs the doctests, which an archive cannot hold. It uploads the archives as
   `nextest-<merge sha>`, kept one day. Debug info is off in this job, so the `--all-features` archive is 579 MB, not
   3.6 GB. Panics keep their file and line.
2. `test-shard`, a matrix of 4, checks out the same merge and runs `nextest.sh run <dir> <i> 4`: shard i of the
   default archive without the database, then shard i of the `--all-features` archive with its own Postgres. Both
   halves always run, and either one fails the shard. `--partition hash:i/4` gives each test to exactly one shard.
   Each archive is extracted into the checkout (`--extract-to . --extract-overwrite`), so `target/` is where the build
   job had it: tests that start a binary use `env!("CARGO_BIN_EXE_server")`, a path fixed at compile time. With
   nextest's default temporary extraction that path did not exist, and every `server::startup` and `server::roles`
   test failed in each shard (4 Dec, every merge on main 202229a).
3. Right after `archive`, `test` runs `nextest.sh smoke <dir>`: with its own `target/` moved aside, the
   `server::startup` tests run from the `--all-features` archive exactly as a shard runs them, then `target/` is put
   back. A broken extraction fails once there, before any shard starts.

A pull request's run is unchanged: `cargo test --workspace` with default features and no database.

Measured in a local run (4 vCPUs, the size of a GitHub-hosted runner for a public repository, kernel c3e40ec, warm
build, `--all-features` suite on Postgres, 827 tests):

| Run | Time |
|---|---|
| `cargo test --workspace --all-features` (before) | 496 s |
| `cargo nextest run`, one runner | 422 s |
| `nextest archive` (build only, cold with debug info off) | 163 s |
| shard 1 / 2 / 3 / 4 of 4 (the build's `target/` was still in place, which hid the extraction bug below) | 105 / 132 / 98 / 114 s (827 of 827 passed) |
| end to end with `nextest.sh` (kernel 1a56f94): `archive` (both builds, cold, plus doctests) | 208 s, 691 MB |
| then `nextest.sh run <dir> i 4`, i = 1..4 (both halves) | 117 / 139 / 112 / 136 s (565 default + 828 `--all-features`, all passed) |

The longest single test (`a_burst_does_not_starve_a_due_reminder`, 77 s) sets the floor for a shard. The sum of all
test times is 1,681 s, so with one runner the suite is bound by its 4 CPUs, not by the harness. Self-test: "tests in
shards" in `selftest.py` (a fake `cargo-nextest`); mutations `ci-nextest-*` in `tests/mutations.d/tool-ci.yaml`.
Measured without a `target/` in the checkout, as a shard runner starts (4 Dec, kernel 202229a, real archives): before
the fix `server::roles` and `server::startup` failed with `NotFound` (the binary); after it, see the shard table in
the branch's NEW post and `smoke` passing 7 of 7.
