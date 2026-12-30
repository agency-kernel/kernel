# Slice 1: tutoring centre, sessions and series (backend)

The first vertical slice on the kernel: a pack (`packs/tutoring`) drives the tables, the access schema, the
lifecycles and the configuration; a module plans series and derives session status; an HTTP edge serves it.

## What works

- **Blueprints → catalog → migration.** `packs/tutoring/blueprints/*.yaml` declare entities (fields, indexes,
  lifecycle with transitions and their causes `user`, `timer`, `webhook`, `flow`, commands, derived rules, timers,
  participants, access attributes) with i18n label keys. `manifest` validates them at load time (unknown states or
  causes, unreachable states, unparseable CEL, missing labels, bad config values). The kernel builds its catalog from
  them and generates the tenant schema `crates/kernel/generated/tenant_tables.sql` (not a migration: a change to it
  needs a new migration, docs/deploy.md "Schema changes") and `packs/tutoring/access/schema.cedarschema`
  (committed; a test fails when they are stale). Nullable columns become optional Cedar attributes.
- **Config registry and reason codes (ADR 024).** `packs/core/config-registry.yaml` declares each key with owner,
  type, scopes and consumers; values resolve platform default → pack overlay (`packs/tutoring/config.yaml`) → tenant
  overlay (`config_values`, admin roles only, only for keys with the tenant scope). Every refusal is
  `{code, params}` with a code from `packs/core/reasons.yaml`, which also gives the HTTP status; every code has a
  label. Fitness tests fail on an undeclared key or code, on a declared key no consumer reads, and on a declared code
  nothing returns. An undeclared key is also refused at run time (`config.undeclared_key`).
- **Period, Series, Occurrence (ADR 021).** A series has an RRULE (`rrule` crate), its own IANA zone (default
  `tenant.time_zone`), exception dates and the period's closed days. Expansion keeps wall time across DST, refuses a
  nonexistent local start, and stops at the period end (the day after `ends_on`, midnight in the period's zone). A
  start after the period end is refused with `series.after_period_end {period_end}`. Monthly series on the 29th to
  31st follow `series.monthly_short_month` (`skip` or `last_day`; the tutoring pack uses `last_day`). The regeneration
  key `(tenant_id, series_id, original_start)` is unique, so regeneration never duplicates. Edits: **this** (move,
  retitle or cancel one; it becomes `overridden`), **this and following** (a new series with `split_from`; the
  following occurrences keep their ids and take the new key), **all** (future, non-overridden ones). The past is
  fixed, and a session is cancelled only before its start (since 22 Dec 2026). Cancelled and moved occurrences keep their state
  in "this and following" and "all" but are re-keyed to the new rule, so an edit never revives or duplicates them.
  The part before a split keeps exactly its instants (`COUNT`), the part after keeps the rest of a `COUNT` (the total
  is unchanged), and `series.max_occurrences` caps the whole series across splits and regenerations.
- **One command = one unit of work.** `Records::batch` runs several writes in one transaction with the same checks as
  one by one; the first refusal undoes them all. A series edit computes every new instant and every addition first
  (a local time that does not exist on one of the days is refused before any write), writes the series first (no
  right on the series: nothing else is tried), then the occurrences, and schedules timers only after the commit.
- **Actor and subject on every command.** `RequestCtx` carries tenant, actor, subject and cause; the trail table
  records all four with the state change. `X-Acting-For` sets the subject, and the kernel accepts it only from the
  subject's guardian (a membership's `children`) or the holder of a live `delegations` row (actor, subject, optional
  `until`); anyone else gets `auth.acting_for_not_allowed` (403). `report.sign` is `subject_only`: refused with
  `command.subject_only` when actor ≠ subject, and with `command.not_subject` when the subject is not the author. A
  command's `subject_field` (the report's `author_id`) cannot change after create (`field.immutable`).
- **Refusal semantics (ADR 024).** 404: the caller cannot see the record. 409: they can see it but its state forbids
  the change, with the command's own `refused` code from the blueprint (`report.already_signed`) or
  `lifecycle.transition_not_allowed`. 403: they can see it but the access rules forbid the change.
- **Derived status.** The occurrence's status is computed by the blueprint's CEL rules from its participations and the
  clock (`cel-interpreter`), materialised by timer jobs at `starts_at` and `ends_at` through the `Timers` port
  (in-process scheduler). Entering `done` or `beneficiary_absent` drafts the report. The `provider_late` timer
  (start + `occurrence.late_alert_minutes`) alerts the beneficiary (in app), the family (SMS, guardian fallback) and the provider (SMS) when the
  provider of a remote session has not joined by the deadline (nobody joins one held on site): each is a row of the kernel outbox, sent once by the dispatcher
  ([messaging.md](messaging.md)).
- **Roles and policies as tenant data.** Principals come from the tenant's `memberships` rows (role, managed units,
  children); system principals (`system_timer`, `system_webhook`, `system_flow`) act only with the nil actor. A
  tenant may publish its own Cedar policy set (`access_policies`, versioned, strictly validated and checked
  translatable); otherwise the pack's applies.
- **HTTP (axum).** `GET/POST /v1/occurrences`, `GET /v1/occurrences/{id}`, `POST /v1/occurrences/{id}/edit`,
  `GET /v1/occurrences/{id}/report`, `GET/POST /v1/series`, `GET /v1/series/{id}`, `GET/POST /v1/periods`,
  `POST /v1/reports/{id}/sign`. Dev JWT (HS256, key generated at start), tenant from the token. Lists return only what
  the caller may see; invisible records are 404, visible ones the caller may not change are 403. Responses carry `local_start` in the record's own zone.
- **Test API (ADR 023, `testkit` feature only, test tenants only).** `POST /test/clock` (set, advance, reset the
  tenant's clock), `POST /test/timers/run`, `GET /test/messages` (channel capture), `POST /test/tokens`,
  `POST /test/scenarios/{provider_ready|family_with_child|series_for_pair}` (built through real commands),
  `POST /test/webhooks/joined` (a normalised presence webhook, run as the system webhook principal). A production
  tenant gets `test_api.production_tenant`, read fresh from the control plane on each call (not from the placement
  cache). Minting tokens and building scenarios need a role listed in `test_api.roles` (the pack lists
  `test_admin`), else `test_api.not_test_admin`. An architecture test checks the routes exist only under the feature.

Kernel hardening in this slice:

- `TenantTx` starts with `tenant_ctx(tenant, write)` (migration 0001, spike S1c): it sets tenant and stamp, takes
  the tenant's advisory lock SHARED without waiting for writes (`tenant.moving` during a move), reads the live
  placement after the lock and sets `search_path` to the tenant's schema only (no `public` fallback). The app's
  placement cache only picks the database pool.
- Residual SQL is three-valued by construction: each condition is rendered with an explicit error predicate following
  Cedar's evaluation order, and each policy counts only when it is true without error, so `unless { resource.x == v }`
  on a NULL `x` grants nothing. Entity literals keep their type. A residual without a `conditions` array, or an
  unknown other than the resource, fails closed.
- The SQL lint accepts only `tenant_id = $1` (the parameter the transaction checks at run time); `lint-allow` lines
  are an explicit, tested list.

## How to run

```sh
docker run -d --name slice1-pg --cpus 2 --memory 1g -e POSTGRES_PASSWORD=postgres -p 127.0.0.1:55451:5432 postgres:17
export KERNEL_TEST_DB=postgres://postgres:postgres@127.0.0.1:55451/postgres KERNEL_REQUIRE_DB=1
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -j 4 -- -D warnings
cargo test --workspace --all-features --locked -j 4
docker rm -f slice1-pg
```

The slice-1 HTTP tests are `crates/server/tests/slice1.rs`: edge cases 1, 3 and 4 of `docs/feature-gaps.md` §2.2,
same-tenant scope probes generated from the blueprints' User-reference attributes, the `subject_only` sign, dev auth
and config overlays. Dev server (one binary, three roles, ADR 027): migrate with `MIGRATE_DATABASE_URL=<owner URL> cargo run -p server --features testkit -- --role migrate`,
then `DATABASE_URL=<app role URL> cargo run -p server --features testkit -- --role api` (listens on `LISTEN`, default
`127.0.0.1:8080`; `/livez`, `/readyz`) and the same with `--role worker` for automation jobs and the outbox.

Edge case decisions the tests pin down:

- 1: the series is anchored in the agency zone; the device zone plays no part (the client sends an instant and the
  series zone). A far viewer's local hour moves across the change, the agency hour does not.
- 3: "none on holidays" skips the closed day (it is not moved).
- 4: the start + 5 min timer judges only the provider's lateness (joined at or before the deadline counts as on
  time); beneficiary absence is decided at the end. A cancelled session stays cancelled; the end-time
  derivation leaves it alone, so no report and no reminder.

## Stubbed or not in this slice

- Identity is dev JWT with a key generated per process; no identity provider (ADR 006), no refresh.
- No real SMS, email or push provider (capture and an in-memory provider stand-in). Messages carry template keys and typed parameters, not rendered text.
- Timers are in process and in memory (lost on restart, one instance); no durable scheduler (ADR 008).
- No video provider at the edge (`video.not_enabled`); presence arrives only through the test webhook.
- Only English labels; no UI. The i18n files exist so every label key resolves.
- Tenant policies and memberships are read on every request (cached by policy version only).
- One pack per process (`manifest::tutoring()`), compiled in. Org and user config levels (ADR 011) are not built.
- No report reminder timer, no participation edits by staff, no capacity, no group sessions.
- Delegations have no HTTP route yet (coordinators create them through the kernel); no UI to manage them.

## Decisions taken in review

- 404 = not visible, 403 = visible but the access rules forbid it, 409 = visible but the state forbids it, always
  with a reason code.
- "This and following" on a `COUNT` series keeps the remaining count (the total is unchanged).
- `series.max_occurrences` caps the whole series across splits and regenerations.

Review findings and the checks that enforce them are in [lessons.md](lessons.md) (C1, C2, S11, S12, S21, R1).
