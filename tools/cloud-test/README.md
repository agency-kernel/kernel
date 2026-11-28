# Test suites in a cloud session

Run the repo's tests inside a cloud session (or any Linux machine with Docker) instead of queueing for the shared
runner's two slots. One idempotent script starts what the tests need. It is safe to rerun: a second run takes
about 0.5 s.

```sh
eval "$(tools/cloud-test/setup.sh pg ui)"      # Postgres 17 + S4 UI deps; exports KERNEL_TEST_DB, KERNEL_REQUIRE_DB, PW_CHROMIUM_PATH
cargo test --workspace --all-features          # same command as CI
(cd spikes/s4-ui && npm run compile && npm run test:unit)
(cd spikes/s4-ui && npm run build:web && npm run build:native-web && npm run test:e2e -- --trace off)
tools/cloud-test/setup.sh compose=spikes/s3-offline && spikes/s3-offline/run.sh all
tools/cloud-test/setup.sh down                 # remove the Postgres container
```

## What `setup.sh` does

| Part | Steps |
|---|---|
| `pg` (default) | Installs `rsync` if missing (the mutation runner needs it). Starts `dockerd` if no daemon answers (needs root). Gets `postgres:17` from Docker Hub, or from `mirror.gcr.io` / `public.ecr.aws` when Docker Hub refuses with 429. Runs `ap-cloud-pg` on `127.0.0.1:55433` (`CLOUD_PG_PORT`). Waits until it answers over TCP, then prints the exports. |
| `pgbouncer` | Runs PgBouncer (transaction mode, one server connection per database, prepared statements on; the image digest CI uses) as `ap-cloud-pgb` on `127.0.0.1:56432` (`CLOUD_PGB_PORT`) in front of `ap-cloud-pg`, and exports `KERNEL_TEST_PGBOUNCER` and `KERNEL_REQUIRE_PGBOUNCER` for the pooled-connection test. Use with `pg`: `setup.sh pg pgbouncer`. |
| `ui` | `npm ci` in `spikes/s4-ui` if `node_modules` is missing. If the pinned Playwright's headless-shell revision is not installed, exports `PW_CHROMIUM_PATH` pointing at the newest pre-installed headless shell; `test/playwright.config.ts` reads it. |
| `compose=<dir>` | Pre-pulls the registry images of a compose project, with the same mirror fallback, so `docker compose up` finds them locally. Images the project builds itself are skipped. |
| `down` | Removes the Postgres container. |

Logs go to stderr and only the `export` lines go to stdout, so `eval "$(…)"` works.

The database is a throwaway: its data directory is a tmpfs and `fsync`, `synchronous_commit` and `full_page_writes` are
off. Every test creates and drops its own database (`kt_<uuid>`), migrates it as the owner and connects as
`kernel_app` (`NOSUPERUSER NOBYPASSRLS`), so forced RLS applies exactly as in CI. `CLOUD_PG_DURABLE=1` gives the
image defaults (disk data directory, fsync on).

Why Docker and not a native install: Ubuntu 24.04 ships only PostgreSQL 16, and `apt.postgresql.org` is not
reachable through the session proxy. `dockerd` starts in about 1 s and the container answers about 2 s after
`docker run`.

## Measured (cloud session: 4 vCPU, 15 GB RAM, 2026-11-26)

| Step | Time |
|---|---|
| `setup.sh` from nothing (daemon stopped, no image; Docker Hub returned 429, the mirror served the image) | 13.4 s |
| `setup.sh` again (everything already up) | 0.5 s |
| `setup.sh` after `docker stop` (fresh tmpfs, init runs again) | 1.5 s |
| `cargo test --workspace --all-features`, cold (empty `target/` and cargo registry; build 2 min 31 s) | 176 s |
| same, warm (no changes) | 22 s (kernel suite 17.9 s, slice-1 HTTP 2.9 s) |
| `cargo fmt --all --check` | under 1 s |
| S4 `npm ci` | 14 s |
| S4 `npm run compile` | 4 s |
| S4 `npm run test:unit` | 308 s (see below) |
| S4 `build:web` + `build:native-web` | 2 s |
| S4 `test:e2e` (Playwright, 4 workers) | 99 s |
| S3 `run.sh all` (npm ci, gen, Postgres + PowerSync up, seed, unit, stack, down) | 57 s |

S4 unit time is the suite itself, not this machine: four tests in `security.test.ts` take 299 s together.
They are the adversarial overlay and the mutation check against the independent oracle, for both agencies: 152, 69, 56 and 22 s.

## Which suites run here

| Suite | Here | Result / reason |
|---|---|---|
| Workspace `cargo test --workspace --all-features` (unit, guardrails, Cedar property, architecture, registry fitness, slice-1 HTTP; Postgres 17, forced RLS, `KERNEL_REQUIRE_DB=1`) | yes | 66 passed, 0 failed, none skipped |
| `cargo fmt --check`, `cargo clippy -D warnings` (CI steps) | yes | fmt clean (under 1 s); clippy `--all-targets --all-features -D warnings` clean (51 s, after the test build) |
| S4 UI unit (`test:unit`) | yes | 24 passed |
| S4 UI e2e (Playwright) | yes, with `PW_CHROMIUM_PATH` | 124 passed, 16 skipped (`expo-export.spec.ts`: needs `npm run export:expo-web` and `EXPO_WEB=1`; not tried) |
| S3 offline (`run.sh all`: config-check unit + PowerSync stack) | yes | 16 + 27 passed. Node 22 runs the `.ts` files, although `engines` asks for Node 24 or later |
| S7 identity (Zitadel) | **no, runner-only** | `ghcr.io` image layers are served from `pkg-containers.githubusercontent.com`, which the session proxy denies, so the Zitadel and mock-SSO images cannot be pulled. Neither has a Docker Hub copy on the mirrors. |
| S1 RLS scale spike | **no, runner-only** | Sized for the runner: Postgres with 6 GB shared buffers, 14 GB / 8 CPU limits, a 20 M-row seed and 1 M-request loads. A session has 4 vCPU and 15 GB. |
| S5 WASM sandbox | not attempted | Needs Rust 1.98 (session has 1.97), the `wasm32-unknown-unknown` target and `wasm-tools 1.263.0`, then release builds of wasmtime. Probably works after `rustup`, but it is long. |
| S2 Cedar | n/a | A benchmark binary (`cargo run --release`), no tests |

## Playwright browser

The S4 lockfile pins `@playwright/test` 1.64.0, which wants headless-shell revision 1248. The session image has revision
1243 under `/opt/pw-browsers`, and the Playwright CDN may be blocked. `setup.sh ui` then exports `PW_CHROMIUM_PATH`
pointing at the pre-installed headless shell. Use the headless shell, not the full `chrome` binary: the full binary
requests `/favicon.ico`, the preview servers answer 404, and every test that asserts no console errors fails (124 of 140).

## Zitadel tests (S7) in a session: what it would take

Allowing the host `pkg-containers.githubusercontent.com` in the environment's network settings should make the two
`ghcr.io` images pullable. That is the only blocker seen here. Not tried: the `tx` image builds `FROM node:24.11-alpine`, which
goes through Docker Hub and may hit the same 429. The Playwright runner image comes from `mcr.microsoft.com`, which
resolved here. Zitadel, mock SSO, tx and runner together ask for about 4 CPU and 3.9 GB, which fits a session.

## Optional environment setup script

Not applied: environment settings are left to the owner. Pasted into the cloud environment's setup script, this
fetches crates, Node packages and the Postgres image before the session starts, and compiles the test binaries. The
first `cargo test` then runs as warm (about 22 s instead of 176 s), at the cost of a longer container start. Each command was run in this
session; the script as a whole was not run as an environment script. A daemon started there may not outlive the
setup phase, so a session still runs `eval "$(tools/cloud-test/setup.sh pg ui)"` once; that takes 1–2 s when the image is cached.

```bash
#!/bin/bash
set -e
[ -d agency-platform ] || exit 0
cd agency-platform
tools/cloud-test/setup.sh pg ui >/dev/null
cargo test --workspace --all-features --no-run -q
```
