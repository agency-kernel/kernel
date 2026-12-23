# The shared runner

Builds, databases and browser tests do not run on laptops: they run on the shared runner (a Linux machine with
12 threads and 37 GB of memory) that every branch mirror lives on. Its capacity is split into **four job slots** of 3 CPUs
and 6 GB each, so four jobs can run side by side without starving each other.

## Running a job

```sh
~/ap-slot <cmd...>      # waits for a free slot, runs the command holding it, passes its exit code through
~/ap-slot status        # which slots are held, by which command
```

A slot is a lock file (`~/ap-slot.1.lock` to `~/ap-slot.4.lock`) held with `flock` for the life of the command, so it is
released when the command ends, even if it crashes. When every slot is busy, `ap-slot` prints
`all 4 slots busy, waiting` and polls every 2 seconds until one frees up.

Inside the job:

| Variable | Value | Use |
|---|---|---|
| `AP_SLOT` | `1` to `4` | Put it in container names and host ports so two jobs never collide |
| `CARGO_BUILD_JOBS` | `4` | cargo parallelism per slot |
| `PLAYWRIGHT_WORKERS` | `2` | pass `--workers=$PLAYWRIGHT_WORKERS` where the config does not read it |
| `NODE_TEST_CONCURRENCY`, `JEST_WORKERS` | `2` | node test runners that honour them |

| `RUSTC_WRAPPER` | `~/.cargo/bin/sccache` | shared Rust compile cache (below); set only when sccache is installed and the variable is unset |
| `SCCACHE_DIR`, `SCCACHE_CACHE_SIZE` | `~/.cache/sccache`, `20G` | one cache for every worktree and slot |
| `CARGO_INCREMENTAL` | `0` | sccache does not cache incremental builds |

Export a variable before calling `ap-slot` to override its cap (`RUSTC_WRAPPER=` turns the cache off for one job).

`~/ap-heavy.lock` (one job at a time) is **deprecated**: it is left in place for scripts that still take it (it does not
take a slot), and new jobs use `ap-slot`.

## Shared Rust compile cache

sccache (installed with `cargo install sccache --locked --no-default-features`, free, local disk only) caches each
crate's compiled output by its inputs, so a second worktree, or a fresh `target` directory, reuses the compiled
dependencies any job has already built. Measured on the runner (`cargo build --workspace --all-targets --all-features`, 26 Nov):

| Build | Time | sccache |
|---|---|---|
| Cold: empty cache, empty `target` | 178 s | 0 hits, 257 misses |
| Warm: a second worktree (another path), empty `target` | 172 s | 216 hits, 41 misses |
| No cache (`RUSTC_WRAPPER=`), empty `target` | 176 s | not used |

The other slot was busy with a Rust build during all three runs. With the cache warm, 84 % of the compile requests
hit, but the full build barely gets faster: this build's time goes to work sccache does not cache (linking the test
and server binaries, build scripts and proc-macro crates, and the workspace's own crates, which change every time).
It can help more where compiling dependencies dominates (`cargo check`, `clippy`); that was not measured. The first thing to try for more speed is the linker (`mold`, free), which this measurement points at.

`sccache --show-stats` (with the same `SCCACHE_DIR`) shows hits and misses. The cache trims itself at 20 GB.

## Mirrors

Each branch worktree is mirrored to `~/Projects/<worktree name>` on the runner with rsync (sources only: no `target`,
`node_modules`, `.git` or `.local`). Build output stays on the runner. After a tool rewrites files there (`cargo fmt`,
regenerated artefacts), copy them back the same way before committing.

## Containers and cleanup

- Name containers `ap-<job>-$AP_SLOT[-<role>]` (for example `ap-checks-pg-1`) and publish ports that include
  `$AP_SLOT`, so a second job in the other slot does not clash.
- Remove a job's containers when it ends (a `trap ... EXIT` in the job script); keep named data volumes only when
  the job is meant to resume from them.
- When a branch is merged and its mirror has no changes left, delete the mirror and its build output. Never delete a
  mirror whose branch is not merged.

## Database tests

Kernel and server tests need a throwaway Postgres 17: start one per slot (`postgres:17`, port `5546$AP_SLOT`, a few
CPUs and 1 GB), then export `KERNEL_TEST_DB` (an admin URL) and `KERNEL_REQUIRE_DB=1` so the database tests cannot be
skipped. Every test creates and drops its own database.

## Mutation runs

`scripts/mutate.sh` (rule S13) copies the repository to a scratch directory and removes one security wall at a time
([tests/mutations.d/](../tests/mutations.d/README.md), one file per area). Run it in a slot, with the database above:

```sh
MUTATE_SCRATCH=<scratch dir> MUTATE_TARGET_DIR=<target dir> ~/ap-slot <db wrapper> scripts/mutate.sh --ci
scripts/mutate.sh --only profile-scope   # the S7 identity stack entry (ci: false), runner only
```

Two options keep a run short:

```sh
scripts/mutate.sh --changed origin/main --jobs 2     # what a branch runs before hand-off
```

- `--changed <base>` runs only the entries whose `file` changed between `<base>` and HEAD (`git diff --name-only
  <base>...HEAD`: the branch's own changes, not what main gained). It looks at the wall's file only, not at the test
  that guards it; a branch that changes only a test runs its mutation with `--only <id>`. With no entry affected it
  prints "nothing to prove" and exits 0. An unknown base exits 2. It combines with `--only`, `--ci`, `--list` and `--check`.
- `--jobs N` runs N entries at a time, 2 by default (`--jobs 1` is serial). Each job has its
  own scratch copy (`<scratch>/j<k>/repo`) and cargo target dir (`<MUTATE_TARGET_DIR>/j<k>` or `<scratch>/j<k>/target`),
  so mutations never clash; each pays one compile cache, so the first run builds N times. Reports are printed in list
  order after the jobs finish and give the same results and exit code as a serial run
  (`tests/mutate-selftest/run.sh`). Run it inside one slot: two jobs share that slot's CPU and memory.

Exit codes are unchanged (0 all caught, 1 not caught or skipped, 2 invalid list or missing database, 64 bad option).

- `--shard K/N` runs part K (from 0) of N. The parts are cut by cost and grouped by what they build
  (`tools/mutations/shards.py`; `python3 tools/mutations/shards.py N` on the entries' JSON lines shows them).

All baselines run first, each distinct command once, on the untouched copy; then each entry is one rebuild and one run,
with its time printed (`time: 9 s, 6 s of it building`). `CARGO_INCREMENTAL=1 CARGO_PROFILE_DEV_DEBUG=0` makes those
rebuilds about five times shorter (the nightly sets both).

CI runs every entry but S9 profile-scope nightly on main and on demand (`nightly` workflow, 14 shards, at most 4 at a
time; a red opens the `nightly-red` issue); profile-scope runs manually on the
runner. Each entry needs `fails_with`, the assertion that guards the wall; a build or load error never counts as caught.
Reusing `MUTATE_SCRATCH` and `MUTATE_TARGET_DIR` across runs is safe: the copy changes only files whose content
differs and gives them the current time, so cargo rebuilds what the last run mutated.

## CI jobs on the runner (no longer: GitHub-hosted only)

**Since the repository is public, no workflow job runs here.** Hosted minutes are free for a public repository, and a
self-hosted runner attached to it would run a fork's pull request code on this machine and receive the secrets and
write tokens of the jobs routed to it. Every job now names a plain GitHub-hosted label; no workflow reads
`AP_RUNS_ON` or `AP_RUNNER_UNTIL`; `tools/ci/selftest.py` ("routing") refuses a self-hosted label, a runner group, an
expression `runs-on` or either variable in any workflow (lesson proc-sh-1). The rest of this section records how the
runner served CI before, for a private repository.

`ci.yml`'s `check` job ran here while the runner was online, and on GitHub-hosted runners otherwise. Measured on the
same commit: GitHub-hosted median 287 s; here 291 s with an empty build directory and 84 s warm (the normal case).

- **Choice (removed):** a `select` job read repository variable `AP_RUNNER_UNTIL` (epoch seconds), refreshed every 5
  minutes, to 10 minutes ahead, while a runner labelled `ap` was registered and online, and set to 0 otherwise.
- **Isolation:** each job runs in a fresh container (image `ap-runner:4`) as a non-root user with no sudo, no container engine socket and no
  host directories. The only host files it sees are the four job-slot lock files. The runner is ephemeral (one job per
  registration) and registered to this repository only.
- **Job slot:** the runner's job-started hook takes a free slot (the same lock files as `ap-slot`) for the life of the
  job and exports `AP_SLOT`. A job waits while all four slots are held.
- **Database:** no service container. A fresh `postgres:17` on tmpfs shares the job's network, so it answers on
  `localhost:5432` exactly like the GitHub-hosted service; it is removed after the job.
- **Build cache:** each runner instance keeps its own build directory volume. `.github/actions/rust-cache` skips its
  steps here.
- **Main runs, newest only:** a push to main runs each workflow in one group per workflow (`<workflow>-refs/heads/main`,
  no commit sha or run id) that is never cancelled. The running main check finishes and only the newest pending one
  waits; GitHub replaces older pending runs in the group, so a burst of merges queues one main run per workflow, not
  one per merge. Pull request runs (cancelled by a newer push) and merge-queue runs (one group per merge commit) are
  unchanged. `tools/ci/selftest.py` ("concurrency") evaluates every workflow's group for each kind of run.
- **Merge-queue commits are not checked twice:** the queue runs every required check on its merge commit and pushes
  that exact commit to main, so the push run of `ci.yml` and `s4-checks.yml` for a commit the queue made (committer
  `merge-queue`, subject `Merge ... via merge queue`) skips the heavy jobs and runs only a few-second `queued` job,
  which keeps the push run decided for the watchdog's main-red line. Any other push to main (the bot, a person, a
  revert) runs everything. `tools/ci/selftest.py` ("main push") evaluates the job conditions for each kind of run.
  The committer and subject are only a declaration (on the free plan nothing restricts who pushes to main, and the
  identity is two environment variables), so `queued` checks evidence only the queue leaves: two parents and the
  `merge-queue/tested` status the queue's land job sets with its job token right after the push. Without it the job
  fails after waiting 2 minutes and main goes red. The selftest runs the job's script against a fake API.
  Any workflow run in this repository can set the mark (every job token with `statuses: write` creates statuses as
  `github-actions[bot]`, on any sha), including a new workflow file on any pushed branch or in the forged push itself.
  So the mark stops a copied identity, an accident or a naive copy, not a deliberate bypass by someone who can push;
  that is the known gap (ADR 028).

### Speed

**Set by the runner image** (`ap-runner:4`, in its `ENV`, for every job and slot; not by any workflow):

| Setting | Value | Effect |
|---|---|---|
| `RUSTC_WRAPPER` | `sccache` | compiled crates are reused across checkouts, slots and after `cargo` invalidates `/cache/target` |
| `SCCACHE_DIR` | `/sccache` | one cache shared by all 4 slots, 20 GB |
| `CARGO_TARGET_DIR` | `/cache/target` | the per-slot build directory volume, outside the checkout |
| Rust toolchain | stable | installed in the image; `dtolnay/rust-toolchain` still runs and adds the job's components |
| `MUTATE_TARGET_DIR` | `/cache/mutate-target` | the mutation builds' cargo target, kept per slot, so a mutation run builds warm |

Before `MUTATE_TARGET_DIR` was kept, every `mutate` job on the runner was a cold build: 20 to 44 minutes per run on a
3-CPU slot. The runner does not set `MUTATE_SCRATCH`: each run copies into a fresh temporary scratch, which
`mutate.sh` removes. Reusing the target dir is safe: the copy gives changed files the current time, so cargo rebuilds
what the last run mutated ("Mutation runs" above). `tests/mutate-selftest/run.sh` unsets `MUTATE_SCRATCH`,
`MUTATE_TARGET_DIR` and `MUTATE_LIST` first, so the runner's value cannot leak into it; `ci.yml` runs it with planted
values to keep it that way.

The workflows never set `RUSTC_WRAPPER`, `SCCACHE_DIR`, `MUTATE_SCRATCH` or `MUTATE_TARGET_DIR` in an `env:` block: a
workflow, job or step `env:` would override the image's value. `nightly.yml` gives `MUTATE_TARGET_DIR` its
GitHub-hosted default (the restored `target`) in the shell, only when it is unset. `tools/ci/selftest.py` fails on
either mistake.

**Set by the workflows.** The jobs that build Rust (`ci` check, `mutations` mutate, `s8-metrics` test) run
`tools/ci/runner-speed.sh` right after checkout, under `if: runner.environment == 'self-hosted'`. It writes to
`$GITHUB_ENV`, so the steps after it pick the settings up; mold is used only when its binary is on `PATH` and passes a
probe, and otherwise the job builds exactly as before. On GitHub-hosted runners the step is skipped (and the script
itself writes nothing there). Same gates either way: no step is skipped and `-D warnings` stays in `RUSTFLAGS`.

| Step | When | What it does |
|---|---|---|
| sccache check | always (self-hosted) | reports whether the image's `RUSTC_WRAPPER=sccache` has its binary on `PATH`; sets nothing |
| mold | `command -v mold`, x86_64 Linux, `cc -fuse-ld=mold` links a probe program | appends `-C link-arg=-fuse-ld=mold` to `RUSTFLAGS` (`-D warnings -C link-arg=-fuse-ld=mold` in `ci`): faster links of the test and server binaries |
| sccache stats | `ci` check, `RUSTC_WRAPPER=sccache` and the binary present, always | `sccache --show-stats` at the end of the job (hits and misses for the table below), never fails the job |
| cargo nextest | not used | `cargo test` stays: nextest runs no doc-tests and stops differently on failure, so the test set and failure behaviour would change |

The first job with mold on rebuilds `/cache/target` once (`RUSTFLAGS` is part of cargo's fingerprint);
sccache does not cache link steps, so mold and sccache add up. `tools/ci/selftest.py` ("runner speed") runs the
script against fake tools (present, absent, failing, wrong architecture, hosted), checks that it never writes
an sccache setting, and checks that every job above runs it before its toolchain, cache and cargo steps.

| `ci` check on the self-hosted runner | Cold (empty `/cache/target`, empty sccache) | Warm (normal case) |
|---|---|---|
| Before (no sccache, no mold) | 291 s | 84 s |
| `ap-runner:4` sccache only (mold off) | to be measured after merge | to be measured after merge |
| `ap-runner:4` mold only (`RUSTC_WRAPPER=` for the run) | to be measured after merge | to be measured after merge |
| `ap-runner:4` sccache and mold | to be measured after merge | to be measured after merge |

### Every job on the runner (`AP_RUNS_ON`, removed)

Removed with the rest of the routing (see "CI jobs on the runner"): the record below is how it worked. When
GitHub-hosted jobs could not start (the plan's included minutes are used up and no spending limit is set), set
repository variable `AP_RUNS_ON` to `["self-hosted","ap"]`. Every workflow job then runs on the runner: plain jobs
through `runs-on: ${{ vars.AP_RUNS_ON && fromJSON(vars.AP_RUNS_ON) || '<hosted label>' }}`, and the jobs that declare a
database service (`ci` check, `mutations` mutate, `s8-metrics` test) through a twin job of the same name that shares
the steps by YAML anchor. Delete the variable to go back (the included minutes reset on the 1st of the month).
Not moved: the generated merge-queue workflows (`select`, `prepare-N`, `land-N`; their checks are the routed
workflows above) and the manual `deploy` workflow (its `build` needs a container engine; `dev`, `staging` and `prod`
hold environment secrets and stay GitHub-hosted until the owner decides). `tools/ci/selftest.py` ("routing") fails on any other job whose `runs-on` ignores `AP_RUNS_ON`; a new
exception goes in its `ROUTING_EXCEPTIONS` with a reason.

### Toolchain pin

The runner image carries the Rust release pinned in `rust-toolchain.toml` (with rustfmt and clippy), so CI jobs skip
the install (`.github/actions/toolchain`). To move to a new release, bump the pin, then rebuild the image with the same
version. Until the image matches, jobs install the pinned version and print a warning.

## Closed pull requests (`pr-closed.yml`)

A pull request's concurrency groups only cancel on a new push, so after a merge or close its queued and running runs
would keep taking slots on the self-hosted runner. `pr-closed.yml` runs once when a pull request closes and cancels
every queued, waiting or in-progress run with the same head branch and head commit, except its own, through the REST
API (`curl` and `jq`; the runner image has no `gh`). It has `actions: write` only and needs no checkout. A pull request
from a fork is skipped: its token is read-only and cannot cancel runs. `tools/merge-queue/selftest.py` checks the file.
