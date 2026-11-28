# Back-office test: learner management — results

**Goal.** Rebuild one real module of an existing tutoring back office (a learner management screen) on this platform:
blueprint + kernel, the S4 UI config rendered by the S4 web renderer, wired to the real slice-1 HTTP API. Measure the
time it takes and what the architecture lacks.

**Verdict.** The architecture is enough for the CRUD core of a back-office screen. List, search, filters, sort, server
paging, detail, a form with sections and validation, row actions with per-record flags from the API, CSV export, KPI
counts, site scoping enforced by the kernel, and a second agency with a different layout and zero code all work
end to end. The module itself needed **0 lines of module-specific code**: a 55-line blueprint, a 22-line cohort
blueprint, 22 lines of policy, 22 lines of labels, and about 170 lines of screen config per agency. What it lacks
is the long tail of a real back office. Look-ups (reference labels, org-unit pickers), computed columns, richer
filters (multi-value, date ranges, dependent), import, upload, wizards and per-mode variants are still missing
(see Gaps). Those are platform work, done once, not per-screen work.

## Timing (wall clock, one agent)

| Phase | Time | Module | Platform |
|---|---|---|---|
| Reading the reference + parity checklist | 5 min | 5 | — |
| Blueprint + kernel (list contract, search, paging, count, field rules, command fields, generic records edge, CSV) | 12 min | ~3 (blueprints, policies, labels) | ~9 |
| UI: schema additions, records adapter, records blocks, drawer, two agency configs | 7 min | ~3 (two configs) | ~4 |
| Tests written (Rust records + fitness, TS fitness, live Playwright at both agencies, seed) | 5 min | ~3 (seed + spec) | ~2 (fitness) |
| Runner queue (shared heavy lock, other jobs ahead) and build/test runs | ~15 min | waiting | waiting |
| Fixes after the runs (B20, B22–B25, fitness hits, validator, lint test, fmt; config: row-action args, page conditions; test locators) | ~17 min | ~4 | ~13 |
| **Total** | **~61 min** (12:57–13:58 UTC), ~46 min of work | **~18 min** | **~28 min** |

The phases interleave: the split per row is an estimate from what was written in each slot. About a quarter of the wall clock
went to the shared runner queue and test runs. Once the platform pieces exist, a second simple entity is roughly the
"Module" column: about 20 minutes of agent work plus one or two test runs.

## Line counts (added lines)

| Kind | Lines | Where |
|---|---|---|
| Module config: pack | 125 | learner + cohort blueprints, policies, labels, pack list |
| Module config: agency A (table + drawers + KPIs + cohorts page) | 197 | `fixtures/tenants/oakridge-tutoring/` |
| Module config: agency B (cards + side detail + two form pages) | 163 | `fixtures/tenants/lumen-learning/` |
| Platform config (core refusal codes + texts) | 16 | `packs/core/` |
| Generic code: Rust (manifest, kernel, records edge), after rustfmt | 991 | `crates/manifest`, `crates/kernel`, `crates/server/src/records.rs` |
| Generic code: TS (schema, compiler, records adapter, records blocks, renderer) | 699 | `spikes/s4-ui/{schema,compiler,runtime,web}` |
| Generated (migration) | 41 | regenerated, not hand-written |
| Test harness (seeded server example) | 130 | `crates/server/examples/seeded.rs` |
| Tests | 1145 | Rust records + fitness + lint 474, TS fitness + oracle 67, live e2e 191, screenshots 81, seed data 332 |
| **Module-specific code** | **0** | (one marked line of debt in the seeded server, B21) |

Counted against main after the merge. For this first module, 485 lines of config sit against 1,690 lines of
generic code. The code is reusable: the next CRUD-like entity costs only the config.

## Test results (final run, after merging main)

On the shared runner, Postgres 17 in a fresh container, with `KERNEL_REQUIRE_DB=1`:
- Rust: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets --all-features -D warnings` are
  clean. `cargo test --workspace --all-features` passes in every test binary, including:
  - kernel 22, manifest 10;
  - slice-1 HTTP 12;
  - records 1 (the end-to-end contract: paging, search, filters, sort, refusals, scoping, flags, field rules,
    grouped counts, CSV);
  - architecture, registry and pack-name fitness.
- Mutation check (first run): removing the coordinator's site condition from the learner policy makes the
  records test fail; restoring it makes it pass.
- TS: typecheck, compile (all agencies, all role sets, sizes and clients), 31 of 31 unit tests. These include the
  S4 security oracle (13 of 13: every reference in every document allowed by the hand-written oracle, the
  adversarial overlay, and the mutation checks going red) and both fitness tests.
- Live Playwright against the real API (seeded Postgres): 6 of 6 at both agencies. They cover:
  - the coordinator sees only own-site learners, and the API refuses another site's learner (404 on get and
    archive, nothing in the export);
  - KPIs, search, filters, sort, paging and CSV;
  - the detail drawer, edit with server and client validation, and create (the list total updates);
  - archive and assign-group row actions with per-row flags;
  - agency B: cards, view toggle, mode filter, side detail and a separate edit page, with no code.
- Screenshots: 5 of 5 capture specs pass (9 images).

## Update after merging main (slice 1 and S4 review fixes, S7)

The branch was brought up to date with main by a merge (no rebase). Main's fixes were kept:
- the unit of work, delegations, the 404/403/409 order and immutable subject fields;
- typed refs, the independent security oracle and no cascade for size overrides.

The merge showed three things the first run had not (B26–B28, logged with checks):
- **Query budget.** Agency A's list page has KPIs, a list, a detail drawer, an edit drawer and two cohort
  look-ups. That is 8 query references against main's budget of 6. Fix: grouped counts in one request
  (`count?by=status,mode`), feeding the three KPI cards from one page data source. Generic, about 60 lines.
- **Typed refs are key-based.** A filter's `options_query` would have escaped the access walk. It is now a typed
  `query` ref.
- **The security oracle needs role differences.** With both roles allowed everything, the S4 mutation check
  cannot go red. Coordinators no longer enrol: create was removed from their Cedar policy, the UI fixture and the
  hand-written oracle. Agency A also gained a config-only cohorts page.

Main's rule that client-time conditions on nodes are a validation error replaced finding B22. Agency B now has
one page per form mode instead of one page with two conditional forms; that was config only.

`Records::batch`: no handler of the generic records API writes more than once. Create, update and each command
are one kernel call each, and each runs in one transaction. A command's lifecycle change and its declared fields
are applied together inside the kernel. So no handler needed the batch. A bulk endpoint (archive the selected
rows) would be its first user; it is not built.

The merge work (conflicts, the three findings, re-runs) took about 70 minutes of wall clock, about half of it in
runner queues. Parity is unchanged at 19 of 29; item 22 now uses the grouped count.

## Parity with the reference screen

Classes: **config** = config only, **generic** = needed new generic platform code (now reusable), **specific** =
module-specific code, **not done**.

| # | Reference item | Result | Class |
|---|---|---|---|
| 1 | Columns: name, level, status, dates | done (name as two columns, options and states shown by label) | config |
| 2 | Columns: badges (gender, minor, special needs), sites, attendance rate | not done: computed columns and reference labels missing (B14) | not done |
| 3 | Search, debounced, server side | done (300 ms, escaped ILIKE on declared fields) | generic |
| 4 | Filters: status, level, group (2–3) | done (single value; options from meta, states, or a query) | generic |
| 5 | Filters: multi-value, date ranges, dependent, tri-state, site autocomplete | multi-value, ranges, empty, relative dates, AND/OR: done by config (`feat/rich-filters`, docs/filters.md); dependent filters and site autocomplete not done (org units, B13) | generic |
| 6 | Per-user filter visibility, RBAC-gated filter groups | saved views per user and shared per role (`feat/rich-filters`); RBAC-gated filter groups not done | generic |
| 7 | Sort | done (the reference has none; declared sort fields, aria-sort) | generic |
| 8 | Server paging with total | done (offset/limit, total, range text) | generic |
| 9 | List / cards toggle | done; per-page persistence not done | config |
| 10 | Side detail with fallback fetch by id, deep link | done (drawer opened by `?id=`) | generic (drawer) |
| 11 | Detail cards: availability grid, subjects, disability | not done (no such fields in the test blueprint) | not done |
| 12 | Form in a side panel with sections | done (agency A drawer, agency B separate page) | config |
| 13 | Validation: names ≥ 2, required, email format, closed options | done: one manifest source for API, UI and DB constraint (H7) | generic |
| 14 | Unique display name (debounced server check) | not done | not done |
| 15 | Site field: picker, single eligible site locked | not done: org units are not records (B13); the form takes a site id | not done |
| 16 | Status change on edit with restricted transitions | done as lifecycle commands (archive, reactivate); archived is a declared read-only state (round 3: reactivation did not exist before) | config |
| 17 | Deactivation date + reason required on archive | not done: a command input takes one field | not done |
| 18 | Row action archive with flag + confirm | done; flag per record from the API (stricter than the reference) | generic |
| 19 | Row action "assign group" (new) | done with an input picker fed by a query | generic |
| 20 | Delete | not done (out of scope; archive replaces it) | not done |
| 21 | Export on current filters | done as CSV (labels, quoting, formula guard, 10k cap); reference is xlsx | generic |
| 22 | KPI cards (3) | done (one grouped count request feeds the three cards; the reference has them on its dashboard) | config + generic (count, grouped count) |
| 23 | Two roles: manager all sites, coordinator own sites, enforced by the API | done (kernel residual; 404 on another site's record, 403 on moving a record out; coordinators do not enrol, 403) | config |
| 24 | Role-dependent UI (actions hidden or disabled) | done at compile time from a fixture, not the kernel (B15) | config (gap) |
| 25 | Empty state | done | config |
| 26 | Import CSV/xlsx with dry run | not done | not done |
| 27 | In-person vs remote variant of the page | partly: the second agency shows a different layout, but one tenant cannot switch by mode (B17) | not done |
| 28 | Remote form: 4 steps, age-dependent rules, code, file upload | not done | not done |
| 29 | Second agency, different organisation, zero code | done | config |

**Score: 19 of 29 done (66 %)**: 8 config only, 11 needing new generic code, **0 module-specific**, 10 not done.
Every item in the brief's scope was done. The misses are the reference's long tail.

## Screenshots

These were taken against the real API, with invented seed data, at device scale factor 2 (desktop 1440 px wide).
They come from `spikes/s4-ui/test/shots/learners.shots.spec.ts`.

Agency A (table, KPI cards, drawers):
- [Manager list, KPI cards on top](shots/a-kpi-cards-and-list.png)
- [KPI cards (one grouped-count request)](shots/a-kpi-cards.png)
- [Manager list filtered on level](shots/a-manager-list-filtered.png)
- [Detail drawer](shots/a-detail-drawer.png)
- [Edit form showing validation errors (too short, bad email)](shots/a-edit-validation-error.png)
- [Coordinator list, own sites only (9 of 14)](shots/a-coordinator-list-own-sites.png)
- [Phone width, 390 px](shots/a-phone-390.png)

Agency B (cards and side detail; same blocks, other config):
- [Cards and side detail](shots/b-cards-and-side-detail.png)
- [Phone width, 390 px](shots/b-phone-390.png)

The phone shots show two gaps, logged as B29 and B30:
- In agency A, row-action buttons are clipped in a narrow column; agency A should collapse to cards on phones.
- The bottom tabs sit mid-image, because a fixed bar lands there in a full-page capture.
- Agency B's "Enrol" icon name is unknown and renders as a dot.

## Review round 3 (independent review, 12 items)

The review found that RESULTS claimed reactivation while a Cedar forbid blocked any edit of an archived learner
and no command left the state. That claim is now true and tested. All 12 items were fixed generically; rows
`bo-1`…`bo-12` (now B31–B41 and H1 in `docs/lessons.md`), each with the test that fails without the fix:
- lifecycle `read_only` states and a `reactivate` command (round trip tested);
- `ref:` fields checked by the kernel against the target's view (404 `field.ref_not_found`);
- per-entity `update.fields` allow-list, `created_at` kernel-owned, the group only through its command;
- CSV guard for leading tab and carriage return;
- page sizes from the declared list limits (H11) and the tenant's page max, the export cap a declared kernel limit, `x-export-truncated` on a capped export, one read snapshot;
- `_can` on detail and the edit form gated on it;
- pack-name fitness: after merging main, one shared scan (`crates/fitness` and its TS twin) that now also covers lifecycle commands, with the planted cases moved into it;
- the UI validator reads the blueprint list contract (drift test);
- subject-only row flags, SQL lint for the browse builders, cross-tenant and LIKE-metacharacter tests;
- one email pattern, served by the meta endpoint.

Agency A gained a Reactivate row action (config only). Parity stays at 19 of 29.

Round-3 run after merging main (b7dc6a9; shared runner, fresh Postgres 17, `KERNEL_REQUIRE_DB=1`, fixtures
only): fmt and both clippy passes clean; `cargo test --workspace --all-features` 154 passed, 0 failed (records 4,
slice-1 12, `crates/fitness` H1/H6/H9/H11/GA4 with the generic records routes declared); TS typecheck, compile and
39 of 39 unit tests (security oracle and the shared fitness scan included); live Playwright 6 of 6 (with the
reactivate round trip). Screenshots were taken in round 3; the merge changed no visible UI.

## Gaps (what the architecture lacks)

Full log with checks: `FINDINGS.md`. Shared ledger rows B1–B30: `docs/lessons.md`.

| Gap | Effect | ADR |
|---|---|---|
| Org units are not records (B13) | No site column, filter or picker; forms take raw ids | 003, 018 |
| No reference display / computed columns (B14) | Foreign keys show as uuids; no badges, aggregates (attendance) | 011, 012 (H8) |
| Compile-time permissions come from a fixture, not the kernel (B15) | UI flags can drift from policy; the API is still the guard | 004, 012 |
| No closed `applies_when` for in-person vs remote (B17, H10) | Mode variants need separate configs | 011, 012 |
| Native renderer not extended (B18) | Records blocks are web only | 012 |
| Mock and records blocks are two code paths (B12) | Each block exists twice until the mock goes | 012 |
| Server state wires modules by name (B21) | Each module still adds a line of Rust | 011, 020 |
| Row actions need explicit `args: { id: row.id }` (B23) | Forgetting it fails at run time, not at compile | 012 |
| Phone width: row actions clip, unknown icons pass (B29, B30) | Compact layouts need an overflow menu and icon validation | 012, 024 |
| Richer filters, import, upload, wizards, multi-field command inputs, xlsx | The long tail above | 012, 024 |
| Lifecycle states have no DB constraint (B16, rest of H7) | Only field options are constrained | 011 |

Fixed generically during the test (now platform features): list contract (B1–B5), field rules with one source
for API, UI and DB (B6, B16), command field lists (B7), the generic records edge with CSV (B10), the pack file
list (B20), block `show_if` in the renderer (B22), refusal texts served from the pack (B24), page refresh after
form writes (B25), and the fitness tests
for pack names in generic code (B19, H1).

## Extrapolation to a ~30-entity back office

Assumptions:
- One agent with this repo; a shared runner for builds and browser tests; a human reviews each screen against
  the reference.
- About 20 of the 30 entities are CRUD-like (list, detail, form, a few commands), like this one. About 10 are
  complex (wizards, uploads, schedules, computed views).
- The gaps above are closed once, before or during the first complex entities.

| Item | Estimate |
|---|---|
| Close the platform gaps once (org units, references/computed columns, kernel-driven UI flags, `applies_when`, richer filters, import, upload, wizard, multi-field commands, native blocks) | 20–30 agent-hours |
| 20 CRUD-like entities × ~1 h (blueprint, two screen configs, tests, a fix round) | ~20 agent-hours |
| 10 complex entities × 3–5 h | 30–50 agent-hours |
| Runner time and review rounds (here the queue and runs were ~25 % of wall clock) | +30–50 % wall clock |
| Human parity review, ~1 h per screen | ~30 human-hours |
| **Total** | **~70–100 agent-hours + ~30 human-hours**, i.e. 3–5 weeks of calendar time with one agent and one reviewer, or less with parallel agents once the platform gaps are closed |

The figure is only as good as one data point: this test measured one CRUD-like entity. The risk sits in the
complex 10, where the reference holds business rules (age-dependent contact rules, availability grids,
attendance) that need read models and rules the kernel does not have yet.
