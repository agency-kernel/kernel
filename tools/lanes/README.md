# Lanes: how a coding session hands work over

Coding sessions ("lanes") push branches and open pull requests as the GitHub App `agency-kernel-lanes`, never as a
person. The app can write branches and pull requests on this repository only. A repository ruleset refuses its
pushes to `main` and to `approved/*` tags, and it has no permission on workflow files, so a lane cannot land or
approve its own work: a reviewer approves with `tools/merge-queue/approve.sh` and the queue lands it.

## Setup (once per session)

The session's environment provides `LANES_APP_ID` and `LANES_APP_KEY` (the app's private key, PEM text or base64).

```sh
git config user.name 'agency-kernel-lanes[bot]'
git config user.email '362483213+agency-kernel-lanes[bot]@users.noreply.github.com'
eval "$(tools/cloud-test/setup.sh pg)"     # Postgres for the kernel tests
```

## Hand-off

```sh
git switch -c <area>/<topic> origin/main     # branch from main
# ... work, commit, run the checks ...
tools/lanes/check.sh                         # every check, one PASS/FAIL line each, full logs in .git/check-logs/
tools/lanes/pr.sh "<title>" "<what it does, checks run, tier>"
```

`pr.sh` runs the leak check, pushes the branch with a one-hour token from `token.sh` and opens the pull request
(a second run pushes to the same pull request). Never put a person's name, handle or email in commits or files.

## Checks

`tools/lanes/check.sh` runs the Rust checks CI runs, with its `RUSTFLAGS="-D warnings"` (appended to yours): fmt,
clippy with and without `--all-features`, `tools/regen.sh --check`, `bump.py --check`, the tests **twice** and the
mutation registry and leak checks. Its `selftests` step runs the contract, regen, CI-gate and lane-check
self-tests; ci.yml's `check` job also runs the licence gate (`--api-only`), the mutation runner self-test, the merge
queue self-test, the watchdog unit tests and the pack checks action, which `check.sh` leaves to CI. It runs on bash
3.2 (macOS) and its self-test is `tools/lanes/selftest.sh`.

The first run after a plain `cargo build` rebuilds the whole workspace: a different `RUSTFLAGS` is a different
build for cargo. Later runs reuse that build.

The tests run with default features and no database (`cargo test --workspace`,
what pull request CI runs, and the only build without `testkit`, so production sign-in) and with
`--all-features` on Postgres (`cargo test --workspace --all-features`, what the queue's merge run adds). Running
only the second once hid a red main for hours.

Before the first step that builds or tests, the `disk` step (`tools/lanes/disk.sh`) checks free space: at least
`LANE_MIN_FREE_GB` (10) on the filesystems of the repository, the cargo target dir and `TMPDIR`, and
`LANE_MIN_PG_FREE_GB` (2) on the cloud-test Postgres data dir when it runs on tmpfs. Below either, the run stops
there with exit 3 and builds nothing: two lane runs died of a full disk, one in the middle of linking. It lists what
to delete and what each frees, biggest first: `cargo clean`, `target/debug/incremental`, a mutation scratch a
killed run left (`$TMPDIR/mutate-scratch.*`), a spike's `target`, and `tools/cloud-test/setup.sh reset`, which
recreates the Postgres container empty (a full tmpfs cannot even drop a database). Nothing is deleted for you;
`tools/lanes/disk.sh --report` prints the list at any time. `scripts/mutate.sh` removes its own scratch builds when
it ends, also when it is interrupted.

Each step's whole output is in its own log; the terminal shows one PASS or FAIL line per step. Read a failing
step's whole log: never judge a run by a filtered tail (`| tail`, `| grep`), which once hid real failures.

In a lane clone whose remote is the transport repository, kernel main is not `origin/main` of a kernel clone: set
`KERNEL_MAIN_REF` (for example `origin/main` when the transport repository's `main` mirrors kernel main, or
`transport/main`) or `KERNEL_MAIN_REMOTE`. `tools/mainref.py` resolves it for the leak check, `bump.py` and
`tools/regen.sh`; with no `<remote>/main` at all it stops and names the fix.
