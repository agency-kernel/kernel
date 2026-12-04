# Agent guide

Read and follow [AGENTS.md](AGENTS.md): findings become rules, review tiers, flow first, test sizes. This file adds the
practical part. Keep it short: every line is read by every session.

## First steps in a new session

1. `git config core.hooksPath .githooks` (pre-commit leak check), once per clone.
2. Read [BRIEF.md](BRIEF.md) for where the work stands, then only the docs your task touches.
3. Tests need Postgres: `eval "$(tools/cloud-test/setup.sh pg)"` (add `ui` for the UI spike), about 13 s.

## Map

| Path | What |
|---|---|
| `crates/kernel-api` | Public types the kernel exposes (contract). Tier 1. |
| `crates/kernel` | Records, RLS, Cedar access, outbox, leases, automations. Tier 1. |
| `crates/manifest` | Pack and blueprint loader and validation (YAML in `packs/`). |
| `crates/server` | axum HTTP layer; every route is declared in `crates/server/routes.yaml`. |
| `crates/adapter-*` | Channels, timers, video: outside effects behind kernel traits. |
| `crates/mod-*` | Modules built only on kernel-api. |
| `crates/fitness` | Architecture checks; pack names in `generated/pack-names.json`, counted exceptions in `allow.yaml`. |
| `config/env.yaml` | Every environment variable the code reads is declared here. |
| `tests/mutations.d/<area>.yaml`, `scripts/mutate.sh` | Mutation checks, one file per area (skill `add-mutation`). |
| `docs/decisions/` | ADRs. A change against an ADR updates it in the same branch. |
| `docs/lessons.md`, `docs/guards.md` | Rules with their checks; your new rows go in `docs/lessons.d/<branch-slug>.md`. |
| `spikes/` | Measured experiments; results in each `RESULTS.md`. |

## Commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features            # what CI runs
scripts/mutate.sh --only <id>                    # one mutation; --ci runs the CI set
python3 tools/leak-check/check.py --range origin/main...HEAD
```

Trim output (`2>&1 | tail -40`, `grep -E 'FAILED|error'`); rerun only the failing test.

## Gotchas

- `crates/kernel/src/lib.rs` and `crates/manifest/src/model.rs` are wiring only (fitness `hotspots`). Kernel code
  lives in feature modules (`records`, `lifecycle`, `session`, `principal`, `policies`, `config`, `limits`, `host`,
  `error`, plus `refs`, `filter`, `views`, `modules`...); manifest types in `model/*.rs`. Add to the feature's
  module or a new one. After moving code, `scripts/mutate.sh --check`.
- New routes, env vars, config keys and pack names are refused by tests until declared (`routes.yaml`,
  `config/env.yaml`, the config registry, `pack-names.json`). Regenerate generated files, never hand-edit them.
- Every config limit has a declared min and max; a tenant value can only lower the platform's.
- Zitadel is AGPL: use its API only, never patch or vendor it.
- No names of real customers, employers or their products, no local absolute paths, no secrets: the leak check
  refuses them. Say "a customer", "an existing platform", "a local run".
- No paid cloud resources or services without the owner's explicit yes. GitHub Actions stays in the free quota.
- This repository is public. Push, open PRs, tag and comment only as `agency-kernel-bot[bot]`, never a personal
  account; never attach a self-hosted runner to it (a fork's pull request would run its code on that machine).

## Skills (`.claude/skills/`)

| Skill | When |
|---|---|
| `ship-branch` | Branch ready: self-review, merge main, checks, PR, short report |
| `review-branch` | Independent review of a branch, at its tier's bar (agent `branch-reviewer`) |
| `fix-gap` | A missing platform capability found while building a pack or module |
| `add-mutation` | Proving a protection's test can fail |
| `fold-lessons` | After merges: fold `docs/lessons.d/*.md` into the shared tables |
| `lane-wake` | A lane session starts or wakes: setup, inbox, push and heartbeat rules (replaces the brief header) |
| `rebase-lane` | Main moved under a lane branch: one commit on the new main, delta proven |
| `queue-triage` | A merge-queue run failed: branch or CI fault, red batch member back, the rest landed |
| `orchestrator-handoff` | The orchestrator session changes: what to write, what to check first |

Never merge your own branch: the orchestrator merges once the tier's review passes.
