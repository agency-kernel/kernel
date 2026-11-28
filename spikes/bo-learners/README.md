# Back-office test: learner management module

Timed feasibility test (26 Nov 2026): rebuild the learner management screen of an existing tutoring back office on
the platform (pack blueprints → kernel → generic records API → S4 config → web renderer), at two agencies with
different organisations of the same module, and measure the time and what the architecture lacks.

- Results, timing, parity and extrapolation: [RESULTS.md](RESULTS.md)
- Findings (each with its generic fix and check): [FINDINGS.md](FINDINGS.md), ledger rows `B*` in
  [docs/lessons.md](../../docs/lessons.md)

## What is where

| Part | Files |
|---|---|
| Module config (pack) | `packs/tutoring/blueprints/learner.yaml`, `cohort.yaml`, learner and cohort policies in `access/policies.cedar`, labels in `i18n/en.yaml` |
| Module config (agencies) | `spikes/s4-ui/fixtures/tenants/oakridge-tutoring` (table + KPI cards + drawers), `lumen-learning` (cards + side detail + form page) |
| Platform: kernel | `crates/kernel/src/browse.rs` (search, filters, sort, paging, total, per-row flags), `query.rs` (field rules, count, ids under a policy), `schema.rs` (CHECK from options) |
| Platform: manifest | field `rules`, blueprint `list` contract, command `fields`, `generic_api`, `default: now`; `build.rs` embeds every pack file |
| Platform: HTTP | `crates/server/src/records.rs` (`/v1/records/<entity>`, `/v1/meta/<entity>`), `examples/seeded.rs` (seeded server for browser tests) |
| Platform: UI | `runtime/src/records.ts` (records adapter, client-side rules), `host.tsx` (async data door, `useBinding`), `web/src/records-blocks.tsx`, schema props, compiler deep query walk |
| Tests | `crates/server/tests/records.rs`, `fitness_pack_names.rs`, `spikes/s4-ui/test/live/` (Playwright on the real API), `test/unit/no-pack-names.test.ts` |

## Run

Rust (Postgres 17 container, see `docs/slice-1.md`): `cargo test -p server --all-features --test records --test fitness_pack_names`.

Browser (Node 24, from `spikes/s4-ui`, `KERNEL_TEST_DB` set): `npm run compile && npm run build:web && npx playwright test -c test/live.config.ts`.
The config starts the seeded API (`cargo run -p server --features testkit --example seeded`) and a static server
that proxies `/v1` to it.

## Debt (module-specific or duplicated code, with reason)

- `web/src/records-blocks.tsx` duplicates the mock blocks (B12): the mock data door stays for the S4 suite; retire it
  or move it behind the async door.
- `AppState` carries the slice-1 module's occurrence blueprint (B21): module wiring in the edge state; marked
  `fitness-allow` in the seeded server.
- No module-specific code was written for the learner screen itself.
