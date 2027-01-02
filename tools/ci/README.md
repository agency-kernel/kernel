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

### UI security suite: in the queue, not on every pull request

`s4-checks.yml` `security` (the UI security suite, 13 jobs, about 160 runner minutes) runs on every merge-queue run,
every `merge_group` event and every push to main. On a pull request it runs only when the pull request changes the
suite or how CI runs it: `tools/ci/s4_security.py` `INPUTS` (the workflow, `.github/actions/merge-queue-merge`,
`spikes/s4-ui/test/unit/security.test.ts` with its weights and the closure of its relative imports). `changes.py`
gives `s4_security=false` only for such a pull request with a readable, non-empty diff; anything else is `true`.
`check` and `tenants` still run on every pull request, so a pull request still gets the type check, the names scan and
the bundles; the suite itself is first run for it by the queue, on the merge it lands.

`security-verdict` stands for the suite: a called workflow whose jobs were skipped reports success to its caller, so the
queue would otherwise read a skipped or cancelled suite as a pass. It passes only when the suite passed, or was skipped
by the gate on a pull request. Adding an import to the suite's harness needs its path in `INPUTS`: the self-test
compares the closure with the list ("s4 security").

```sh
python3 tools/ci/selftest.py                      # planted diffs, wiring, cache prune (seconds; a ci.yml step)
python3 tools/ci/changes.py --mutation-paths      # the paths list for mutations.yml after adding a mutation
```

`concurrency.py` evaluates each workflow's `concurrency` group for a push to main (one group, newest pending run only,
never cancelled), a pull request (cancelled by a newer push) and a merge-queue run (one group per merge commit); the
self-test runs it on every workflow and on planted violations (docs/runner.md, "Main runs, newest only").

`.github/actions/rust-cache` caches the cargo registry, git checkouts and dependency builds (`actions/cache`, keyed
on job, rustc version and `Cargo.lock`); before saving it prunes the workspace's own crates from `target`.

## Changed-crate tests

A pull request's `test` job runs `cargo test` only for what its change can break (p-changed-crate-tests):

1. `tools/ci/changes.py` writes `crates=`: the folder names under `crates/` that the pull request changes, if every
   change that is not a document sits in `crates/<name>/` (a folder with a Cargo.toml) or in `CRATE_READERS`. That
   map names, for files outside `crates/`, the crates whose tests read them (found by searching every crate's Rust
   sources for the path; fitness is always added):

   | Files | Read by the tests of |
   |---|---|
   | `docs/lessons.md`, `docs/guards.md`, `docs/lessons.d/`, `tests/mutations.d/`, `tools/`, `scripts/`, `.github/`, `.claude/`, `.githooks/`, `spikes/` | fitness only |
   | `docs/contract-*.md`, `contracts/starter/` | manifest |
   | `contracts/` (frozen versions) | server |
   | `config/env.yaml` | server |

   Anything else (packs, embedded by manifest, so nearly every crate; root test fixtures such as `tests/packs/`;
   Cargo.lock; other config) gives `all`. A push, a dispatch and the queue's merge run always give `all`. A new
   test that reads a file outside its crate adds a row here and in `CRATE_READERS`, or that file's changes skip it on
   pull requests (the queue still runs it). The ci self-test names any Rust string literal outside fitness that starts
   with a `CRATE_READERS` path in a crate not listed for it (`changes.py unlisted_readers`), so a forgotten row fails
   the pull request that adds the test. `docs/contract-*.md` also counts as read by checks, so a change to it
   alone builds.
2. `tools/ci/test_scope.py` turns that into `cargo test` arguments with `cargo metadata --no-deps` (offline):
   `-p` for each changed crate, each crate that depends on one, directly or not, and `fitness` (the architecture
   checks read every crate). `all`, an unknown name or a failed cargo call gives `--workspace`. So does a narrowed
   set whose dependency features (`cargo tree`) differ from the workspace's: the cache holds the workspace's build,
   and cargo resolves features for the selected packages only, so such a run would rebuild those dependencies. The
   one such case today, num-traits/std from kernel's proptest, is closed by a dev-dependency of fitness.

Nothing lands on a narrowed run alone: the queue's merge run still runs every test of both builds in shards (below).
So a test that a narrowed pull request run skipped still runs once before the merge lands. Measured numbers are in
this section's table (filled from the branch's NEW post). Self-test "changed-crate tests" in `selftest.py`; mutations
`ci-crates-*`, `ci-scope-*`.

## Tests in shards

The queue's merge run builds the tests once and runs them in 14 shards (`nextest.sh`, cargo-nextest at a pinned
release, checked against its sha256):

1. `ci.yml` `test` builds two nextest archives, default features (the only build without testkit, so production
   sign-in) and `--all-features`, and runs the doctests, which an archive cannot hold. It uploads the archives as
   `nextest-<merge sha>`, kept one day. Debug info is off in this job, so the `--all-features` archive is 579 MB, not
   3.6 GB. Panics keep their file and line.
2. `test-shard`, a matrix of 14, checks out the same merge and runs `nextest.sh run <dir> <i> 14`: shard i of the
   default archive without the database, then shard i of the `--all-features` archive with its own Postgres. Both
   halves always run, and either one fails the shard. Each shard lists both archives and deals their tests by
   measured time (`shard_plan.py`, from `test-times.txt`; see "Tests by measured time"), so each test runs in
   exactly one shard.
   Each archive is extracted into the checkout (`--extract-to . --extract-overwrite`), so `target/` is where the build
   job had it: tests that start a binary use `env!("CARGO_BIN_EXE_server")`, a path fixed at compile time. With
   nextest's default temporary extraction that path did not exist, and every `server::startup` and `server::roles`
   test failed in each shard (4 Dec, every merge on main 202229a).
   Before an archive is extracted, both jobs run `free-disk.sh`. It removes toolsets no job uses (.NET, Android,
   GHC, CodeQL) and logs `df -h`. The merge run's `test` job ran out of space twice on 31 Dec while it extracted
   `all.tar.zst`. A pull request's `test` job extracts nothing, so it skips the step. Since 1 Jan it frees in the
   background (`free-disk.sh start`) while the cache restore (`test`) or the archive download (`test-shard`) runs,
   and `free-disk.sh wait` before the first nextest step prints its log and fails as it failed: it took 1.4 to 3.0
   minutes of each of those jobs.
3. Right after `archive`, `test` runs `nextest.sh smoke <dir>`: with its own `target/` moved aside, the
   `server::startup` tests run from the `--all-features` archive exactly as a shard runs them, then `target/` is put
   back. A broken extraction fails once there, before any shard starts.
4. `test-regen`, beside `test` from the start of the merge run, checks the generated files (`regen.sh --check`) and
   saves the build cache (`ci-test`, after building the default-features tests that a pull request's `test`
   restores it for). In `test` both came after the upload of the archives, and a job ends only after its last step:
   in merge run 53120595834 (1 Jan) the shards waited 1.4 minutes for the check and 5.0 for the save. A pull request
   keeps both steps in `test`, where the merge run's `test` now runs its cache action with mode `none`.

Why 6 (25 Dec): with 4, over six merge runs, a shard took 7.5 to 14.9 minutes against a limit of 15, shard 2 always
10.9 or more; run 51797650572 lost its whole batch to that limit, with no failed test, and landed its approvals one
by one. When the longest shard passes 12 minutes again, add shards; do not raise the limit.

Why 10 (26 Dec): with 6, merge run 51959900487 cut shard 6 at its 15-minute limit after 325 of its 328 tests, none
failed, and the run before took 14:01 and 13:12 for its longest two. The same suite in 10 parts puts about 6/10 of a
six-way shard's tests in each, while each shard's fixed part (checkout, two archives, Postgres) stays. The longest
single test, `server::import` `a_large_file_makes_its_good_rows_and_names_the_bad_ones` (over 3 minutes: 560 rows
through the whole create path), is the floor for one shard.

Why 14 (27 Dec): with 10, merge run 52096524713 cut shard 4 at its 15-minute limit with no failed test, its tests
still passing, so the batch of two was tested again one branch at a time. In the retry shard 4 took 14:00 and shard 6
12:12. Fourteen shards take 14 of the account's 20 runner slots while they run: the queue runs one merge run at a
time (`merge-queue.yml`, `max-parallel: 1`) and the nightly's mutations take 4 at most, so 18 is the most both use.

Why 20 minutes (28 Dec): with 14, merge run 52395801072 cut shard 12 at its 15-minute limit after 158 of its 182
tests, none failed, and its batch of two was tested again one branch at a time; merge-run shards took 12 to 14
minutes. Fourteen shards are the last step by count (with the nightly's 4 they take 18 of the 20 runner slots), so
the limit of `test-shard` goes from 15 to 20 minutes until the slow tests are dealt out by measured time. The
earlier rule "add shards, keep the limit" stops here; a shard past 17 minutes means that time-based split is due.

Why 30 minutes (1 Jan): merge run 53097471729 lost a shard to the 20-minute limit twice, none of its tests failed:
shard 10 (a batch) and shard 6 (one branch). Each timeout cost a bisect round, and no approval landed for over an
hour. Shards took 12 to 14 minutes on 28 Dec; the suite has grown since, and `--partition hash` deals the slow tests
out by name, not by time, so one shard can get several. 30 minutes is half again the limit that was hit. It is a
stopgap: a shard past 25 minutes, or a second timeout at 30, means the split by measured time is due before the
limit moves again. The hosted minutes are free for a public repository; a shard that passes stops at its own time.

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

## Tests by measured time

Since 1 Jan the shards deal the tests by time, not by name. Merge run 53120595834 lost shard 10 of 14 to its 20-minute
limit in every attempt (195 of 205 tests done) while other shards took 8 minutes: `--partition hash` had put several
slow tests in one shard. `nextest.sh run` now lists both archives, and `shard_plan.py` places every test, slowest
first, on the least loaded shard, with the time `test-times.txt` has for it. A test the file does not know (a new
one) counts as the median. Every shard computes the same plan from the same inputs, so each test runs in exactly one
shard; `shard_plan.py show` prints every shard's planned seconds into the shard's log.

Both files live in the tested tree, so a change acts on the merge run that tests it. `ci.yml` does not: the queue
calls it from main, so a new limit or shard count waits until it lands.

Refresh `test-times.txt` when shards drift apart. It takes one line per test: archive (`default` or `all`), binary id,
test name and seconds, tab-separated. Make the lines from a run's output:

    cargo nextest run --workspace --no-fail-fast --status-level pass | python3 tools/ci/shard_plan.py times default
    cargo nextest run --workspace --all-features --no-fail-fast --status-level pass | python3 tools/ci/shard_plan.py times all

Use the times of a local run only. The budget reads them as local seconds: `CI_PER_SECOND` already holds the 2.2 by
which CI is slower. Times from a merge-run shard's log (`gh run view <id> --log`) must be divided by 2.2 first, and
one file must not mix the two kinds: the plan would deal them wrongly too.

Every test counts at least 0.05 s, its start-up, so the many tests measured at 0.0 s spread over the shards. A list
that names no test, or that is not in the shape the planner reads, fails the shard: 14 green shards must not have
tested nothing.

The budget: `shard_plan.py budget --times tools/ci/test-times.txt --of 14` plans every test of the file and fails when
a shard would take more than 16 minutes on CI, a margin under the job's limit. The self-test runs it, so a refresh of
the times that breaks the margin fails the gate. A new test counts at the median until its time is in the file, so a
slow new one is caught at the next refresh, not before. Its CI estimate, the constants at the top of
`shard_plan.py`, is 2 minutes for the lists and extractions plus 0.55 s for each planned second. It came from 1 Jan:
CI ran the tests it timed 2.2 times slower than a local run, 4 at a time. Each shard prints its estimate beside its
plan; if a shard's real step time drifts from it, correct the constants. When the check fails, add shards in `ci.yml`
or make the slow tests faster.

