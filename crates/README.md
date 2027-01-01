# Crates

The kernel (one door to the database), ports for modules, the occurrences module, capability adapters, the pack
manifest loader, the test kit and the HTTP edge. Slice 1 is described in `docs/slice-1.md`.

| Crate | What it is | May depend on |
|---|---|---|
| `kernel-api` | Ports (traits and plain types) modules and adapters use: `Records` (with `command`; records 1.1: `ListQuery.filter`, a typed `ListFilter`), `Settings` (`setting_for` by target), `Clock`, `TimerHandler` (module code run inside a durable timer job's transaction), `Channels`, `VideoRooms`, `RequestCtx` (tenant, actor, subject, cause), `Reason` (`{code, params}`), `Value`, the closed targeting vocabulary (`targets::Dimension`, `Targets`). No database type. | `uuid`, `chrono`, `serde_json`, `thiserror` only |
| `manifest` | Pack loader (ADR 011, 018, 024): blueprints (fields, lifecycle with causes, commands, derived rules in CEL, timers, access attributes), config registry and pack overlay (with targeted values), reason codes, labels, module manifests (`packs/<pack>/modules/<id>.yaml`: what a module provides, what it needs with semver ranges, the commands its code runs) and the module dependency resolver, the targeting vocabulary and resolver (`targets`: `applies_when`, most specific match, publish-time ambiguity check), routes, pages and overlays (`ui`). Validates everything it can at load time. | `kernel-api`; no database crate |
| `kernel` | The one door. `TenantTx` (first statement `tenant_ctx(tenant, write)`: tenant and stamp transaction-locally, move lock for writes, `search_path` from the live placement), the tenant-bound query builder (bound `tenant_id = $1`), the catalog and migration generated from blueprints, lifecycle and command checks with a trail row per change, config overlay resolution, roles and policies as tenant data, Cedar access (TPE residual to three-valued SQL, fail closed), leased work queues (`lease`) and the messaging outbox and `Dispatcher` (`messaging`). `testkit` feature: `TestDb`. | everything it needs |
| `mod-occurrences` | Occurrences, periods, series (RRULE, IANA zone, exceptions, this / following / all edits, regeneration key), derived status and timers, reports. Module `scheduling` (`packs/tutoring/modules/scheduling.yaml`): the commands it runs come from its manifest's `bindings` (slots `seal`, `void_one`). Debt H4: its entity and table constants. | `kernel-api`, `manifest` |
| `mod-matching` | Matching (ADR 022): candidates as two typed list filters through the record port (the kernel compiles them inside the caller's view residual), scoring from the pack's weighted rules, proposals a person accepts (one unit of work: the outcome, the ledger's module-only take, the proposal's module-only accept), group drafts that write nothing until confirmed. Module `matching`; everything about the pack comes from its `matching.yaml` (no entity, field, state or command named in code, no debt). | `kernel-api`, `manifest` |
| `mod-reports` | Report sections per participant and score rows per beneficiary (a child table), opened from the roster and config; the daily site staff report (local day, the reader's view). Module `reporting` (`packs/tutoring/modules/reporting.yaml`, needs `scheduling`): its tables come from its bindings (`handover`, `clearance`) and the `ref`s of their fields, no table constant. Validation, correction, locks and reminders are blueprint and automation config. | `kernel-api`, `manifest` |
| `adapter-ai` | `Assistant`: the gate in front of every AI provider (connection, feature switch, monthly limit, record of calls), and a simulated provider. | `kernel-api` only |
| `adapter-content` | `LearningContent`: the gate in front of every learning platform (role, page of the class, connection, short life of the link), and a simulated platform. | `kernel-api` only |
| `adapter-calendar` | `Calendar`: the gate in front of every outside calendar (connection, what the agency lets an entry show), and simulated calendars. | `kernel-api` only |
| `adapter-document` | `Reader`: the text of a PDF handed in, read in a process of its own with little memory and time, and `date_after`, the date it gives after a word. Nothing leaves the server or is kept. | none of ours |
| `adapter-crm` | `Crm`: the gate in front of every outside CRM (connection, switch, the fields the agency chose and their names), and a simulated CRM. | `kernel-api` only |
| `adapter-ai-http` | The AI providers reached over HTTPS, each one `Service` behind the gate of `adapter-ai`: Anthropic, Groq, OpenAI, Gemini. Tested on local fake servers only; not on offer yet. | `kernel-api`, `adapter-ai` |
| `adapter-training` | `Training`: the gate in front of every outside training platform (connection, switch, the group of each mode), and a simulated platform. | `kernel-api` only |
| `adapter-crm-hubspot` | A CRM behind the gate of `adapter-crm`: HubSpot's contacts. Tested on a local fake server only, not on offer. | `kernel-api`, `adapter-crm` |
| `adapter-video` | `VideoRooms` adapters: `StubVideoRooms` (in memory, `.invalid` links), `NoVideo`. | `kernel-api` only |
| `adapter-inbound` | The checks every signed message from an outside provider passes (`Entry`), and `Simulator`, a stand-in provider. A provider is one `InboundVerifier` in its own adapter crate. | `kernel-api` only |
| `adapter-channels` | `Channels` adapters, each declaring its mode: `CaptureChannels` (default, nothing leaves), `NoChannels`, `ProviderStub` (sandbox or live stand-in, no network); the `conformance` suite every adapter must pass ([messaging.md](../docs/messaging.md)). | `kernel-api` only |
| `testkit` | Test API pieces (ADR 023): per-tenant controllable clock, scenarios built through real commands. | `kernel-api`, `mod-occurrences` |
| `fitness` | Source and artefact scans for the agreed rules (no code of its own in the product): names read from `packs/*/`, comparisons with them, literal limits, untyped JSON, closed-list drift, route registry, migrations, environment schema. Exceptions only in `allow.yaml`, each with a reason. | `regex`, `serde_yaml_ng` only |
| `server` | Host: axum edge, dev JWT auth, `/v1` API, `/test` API behind the `testkit` feature. The only crate besides the kernel allowed to depend on it. | everything it wires |

Request path: module calls a port, then the kernel resolves the principal (`Directory`), computes the Cedar residual
for the action, routes the tenant to its placement, opens a `TenantTx` and runs the builder's statement, then
commits. Create and update re-check the stored row against the access condition inside the same transaction and roll
back if it fails.

## Guardrails and the rule each one enforces

| Guardrail (test) | Enforces |
|---|---|
| SQL lint R1, tenant predicate (`kernel::guardrails::lint`; `kernel/tests/lint_rules.rs`, `src/tests/lint_kernel_sql.rs` lints every builder output and fixed statement) | ADR 003 §2.2 "every query has an explicit, bound `tenant_id = $t` predicate" and "Build: a SQL lint rejects queries on tenant tables without a `tenant_id` predicate" |
| SQL lint R2 and R3, `SET` without `LOCAL` and `set_config(..., false)` (same files, plus `kernel/tests/architecture.rs::no_session_level_settings_anywhere` over every `.sql` file and Rust string literal) | ADR 003 §2.1 "sets the tenant transaction-locally" and "Build: [the lint rejects] any `set_config(..., false)` or `SET` without `LOCAL`"; Consequences "nothing may rely on session state" |
| SQL lint R4, unparseable or unhandled statements on tenant tables are violations | ADR 003 enforcement, fail closed (ADR 014: a check that cannot decide refuses) |
| Skewed-plan test (`src/tests/skewed_plan.rs`): tiny and huge tenant in one hash partition, generic plan planned for the tiny one and reused for the huge one must index-scan the primary key (detail, update) or `(tenant_id, starts_at)` (list), with and without the access filter | ADR 003 "Why (S1 evidence)" finding 1 and "CI: a skewed-data fixture (tiny and huge tenant in one partition) checks each query's generic plan uses the intended index" |
| One-connection pool-leak test (`src/tests/pool_leak.rs`): session-level `app.tenant_id` and stamp left on the only pooled connection; the naive policy leaks, the fail-closed one returns 0 rows, the kernel on the same connection sees only its tenant; an unfinished `TenantTx` closes its connection | ADR 003 §3 "fail-closed policy", "CI: a one-connection pool test checks that a session-level leftover returns 0 rows" |
| Cedar property test (`src/tests/cedar_property.rs`): generated principals (roles, scopes, children, actor) and actions; SQL filter rows equal per-record `Authorizer` decisions over 3,000 records in 2 tenants, 0 cross-tenant rows (`KERNEL_PROPTEST_CASES`, default 32) | ADR 004 "the S2 property test runs in CI on every Cedar upgrade"; `cedar-policy =4.15.0` pinned |
| Fail-closed shapes (`src/tests/access_shapes.rs`): unmapped attributes, unknown operators, set attributes, other resource scopes, hierarchy without closure table are errors; errors map to `Forbidden`; `check_publishable` rejects such roles | ADR 004 "roles whose residuals contain shapes the translator does not know are rejected when published" |
| Isolation attacks (`src/tests/isolation.rs`): read, update, stamp another tenant, unknown tenant or actor, internal table; RLS alone inside a `TenantTx` hides other tenants and refuses foreign stamps | ADR 003 §1 "forced RLS" (second wall) and §2 (one door) |
| Placement routing (`src/tests/placement_routing.rs`, `placement::tests`): shared, own schema, own database, moving (reads continue, writes `tenant.moving`), corrupt placement makes only that tenant unreachable; a stale cache does not pick the schema; the move lock refuses writes without waiting; the own-schema `search_path` has no `public` fallback | ADR 003 §2.3 and §4, rules 4-5 (spike S1c) |
| Three-valued access SQL (`cedar_property::nullable_attributes_under_unless_match_cedar`, `access_shapes`): optional attributes read without `has` under `unless`, `!`, `||`, `if`; typed entity literals; residuals without `conditions` and unknowns other than the resource fail closed; nullable columns are optional Cedar attributes, so strict validation refuses unguarded reads at publish | ADR 004 (fail closed, SQL equals Cedar) |
| Generated files (`src/tests/generated.rs`): `generated/tenant_tables.sql` (the tenant schema, not a migration) and `packs/tutoring/access/schema.cedarschema` equal what the blueprints generate (`KERNEL_WRITE_GENERATED=1` rewrites them); a schema change with no new migration fails early (`schema changed: add migrations/NNNN_<name>.sql`) | ADR 018 (blueprints are the source) |
| Migrations (`src/tests/migration_schema.rs`, `migration_lock.rs`): the migrations on an empty database give the generated tenant schema, compared on the catalog; a landed migration never changes (`generated/migrations.lock`, GO2) | ADR 027, GO2 |
| Registry fitness (`kernel/tests/registry_fitness.rs`): every `ConfigKey("...")` is declared and every declared key is read by its consumers; every reason code built in code is declared, used and labelled | ADR 024 |
| Architecture tests (`kernel/tests/architecture.rs`): no crate but `kernel` depends on a database crate, and only the `server` host depends on `kernel`; the test API is compiled only with the `testkit` feature; `lint-allow` lines are an explicit, tested list; no SQL, `set_config` or `search_path` in module or adapter sources; `kernel-api` dependencies allow-listed; `db` is private and no public kernel item names a driver type | ADR 003 "Build: the database crate is visible only to the kernel"; ADR 010 capabilities are traits in `kernel-api`; ADR 014 crate boundaries as fitness functions |
| Fitness tests (`crates/fitness/tests/`): H1 and H6 names scan, H7 closed-list drift, H9 JSON schemas, H11 literal limits, GA4 route registry, GT1 and GT12 migrations, GC2 environment schema; each has a broken-input test next to it | `docs/lessons.md` H1, H6, H7, H9, H11; `docs/guards.md` GA4, GT1, GT12, GC2 |
| Generated same-tenant scope probes (`server/tests/slice1.rs::same_tenant_scope_probes`, from `server/routes.yaml` and the blueprints) | GA3 |
| Modules per tenant (`kernel/src/modules.rs`, `server/src/modules.rs`; `server/tests/modules.rs`): the `modules.enabled` value says which modules a tenant has; the kernel refuses an off module's records and the edge hides its routes, both with `route.not_found` (like an unknown route); a stored set this build does not accept fails closed (`module.set_invalid`), publishing a set resolves the dependency graph (`module.unknown`, `module.missing_dependency`, `module.version_conflict`, `module.cycle`) | Gap 4; `docs/lessons.md` |
| Mutation runner (`scripts/mutate.sh`, `tests/mutations.d/`): removes each wall and requires its test to fail with the wall's own assertion (weekly in CI, except S9 profile-scope: manual on the runner) | S13 |
| CI (`.github/workflows/ci.yml`): `cargo fmt --check`, `clippy -D warnings` (with and without features), `cargo test --all-features` with a Postgres 17 service container; `KERNEL_REQUIRE_DB=1` makes skipped database tests a failure | ADR 014 "every architecture rule is an automated check" |

## Running

```sh
cargo test -j 2                                   # database tests are skipped without a database
docker run -d --name kernel-pg -e POSTGRES_PASSWORD=postgres -p 127.0.0.1:55433:5432 postgres:17
KERNEL_TEST_DB=postgres://postgres:postgres@127.0.0.1:55433/postgres KERNEL_REQUIRE_DB=1 cargo test --all-features -j 2
docker rm -f kernel-pg
```

Each database test creates its own database (`kt_<uuid>`), migrates it as the owner and connects as `kernel_app`
(no superuser, no `BYPASSRLS`), then drops it.

## Stubbed or not yet built

See `docs/slice-1.md` for slice 1. Kernel-level gaps that remain:

- One `TenantTx` per port call; no multi-statement transactions for modules yet; only `BEGIN` and the context are
  pipelined, not the whole request (S1b pipelined everything).
- `adapter-video` calls no provider; no conformance suite yet (ADR 010).
- Migrations are SQL files applied by the tests; no migration runner, and the app role name `kernel_app` is fixed.
- Placement moves (copy, freeze, switch) are not scripted here; the database side (`tenant_ctx`, move lock) and the
  router exist. Lost-connection retries (ADR 003 rule 5) are not built.
- No CI check yet that every tenant table in the database has RLS forced and the fail-closed policy (ADR 003 CI
  bullet one); `kernel_protect` applies it to every generated table.
