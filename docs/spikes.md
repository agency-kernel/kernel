# Spikes before the core

Three short experiments that can change the data model or the kernel. Each is time-boxed, runs locally, costs nothing,
and ends with a decision record update (accepted, changed or rejected). Throw-away code lives in `spikes/<name>/`.

## S1. Row-level security at 1,000 tenants (ADR 003)

**Question:** do shared tables with forced RLS stay fast and leak-free at realistic scale, behind a transaction-mode pooler?

**Setup:** Postgres 17 + PgBouncer (transaction mode) in Docker. Seed 1,000 tenants with a skewed size distribution
(800 small, 190 medium, 10 large), about 20 M occurrences and 60 M participations. Rust test client (SQLx) runs mixed
traffic: list, detail, insert, update, with `SET LOCAL app.tenant_id` per transaction.

**Success criteria:**
- p95 under 30 ms for indexed list and detail queries, for small and large tenants alike.
- Zero cross-tenant rows across 10 M randomized requests, including with pooled connections reused between tenants.
- Query plans use the `tenant_id`-first indexes (no sequential scans on large tables).
- Moving one large tenant from shared tables to its own schema works with a scripted copy and a cutover under 5 minutes.

**Time box:** 3 days.

## S2. Cedar list filtering (ADR 004)

**Question:** can one policy decision filter lists in the database, or do we need our own query planner?

**Setup:** the role and scope examples from the architecture page (site coordinator, tutor, parent, substitute, field
masking) compiled to Cedar. Try partial evaluation (feature flag) to produce residual policies, then translate the
residuals to SQL `WHERE` clauses over the S1 schema. In parallel, sketch the fallback planner for a restricted subset
(equality, `in`, relationship membership, time windows).

**Success criteria:**
- For every example role, the SQL filter returns exactly the rows the point decision allows (property test: 100,000
  random records, list result equals per-record decisions).
- Translation runs under 2 ms per request after caching per role and config version.
- Clear verdict: partial evaluation usable now, usable with limits, or fallback planner needed.

**Time box:** 4 days.

## S3. Offline sync (ADR 016)

**Status (26 Nov 2026):** prepared in `spikes/s3-offline/`; first run on small data green (isolation, forged parameters,
revocation, 50 offline writes, conflict rules, slot). Device builds, 10k rows and load still to run. See its README.

**Question:** does self-hosted PowerSync (Apache-2.0, Open Edition) fit an Expo app with our API, RLS and access scopes?
Research found that its replication bypasses RLS, so the generated sync config is the only read-side tenant boundary.

**Setup:** PowerSync service self-hosted next to the S1 database (direct replication connection, `wal_level=logical`).
Minimal Expo dev build showing a coordinator's occurrences and a caregiver's visits. Sync streams generated from a
blueprint and access scopes, tenant id from the signed token. Writes go through the Rust API with UUIDv7 ids and
idempotency keys.

**Success criteria:**
- Tenant isolation on the device: two tenants on shared tables; a user's local SQLite never holds another tenant's rows;
  a forged or edited client parameter changes nothing.
- Generated sync config equals API visibility for sample users (same rows).
- Revocation: removing a role, membership or row scope removes the rows from the device on next sync; time measured.
- Offline writes: 50 mutations offline, reconnect, applied in order, retries after a 5xx are not duplicated, one write
  rejected by the API does not block the queue.
- Each conflict rule works: last write wins (notes), field merge (contact details), server decides (attendance).
- Expo dev build on iOS and Android, 10k-row initial sync time and memory, resume from background.
- Replication slot retention and lag under the S1 write load; sync service CPU and memory with ~500 simulated clients.

**Fallback:** Electric for reads plus our own write queue, only if PowerSync fails isolation or revocation (Electric's
Expo support is undocumented, so it would need its own check).

**Time box:** 4 days.

## S4. UI resolver (ADR 012)

Goal: show that one block library gives two completely differently organised agencies (see `docs/ui-config.md`,
section 3) with no code, on web and Expo, and that the UI config cannot widen access.

- 6 primitives (stack, grid, split, tabs, region, repeat) and 5 blocks (table, detail, form, tile, calendar).
- Server compiles tenant config → screen documents per role set, size class and client capabilities.
- Pass: both example agencies render on web and Expo at all 5 size classes; same accessibility tree on both
  renderers; 320 px reflow; screen document ≤ 32 KB gzipped; removing all visibility rules changes no API
  decision; an unknown block falls back safely on an old client.

**Result (26 Nov 2026, revised after review): passed.** Code and full numbers: `spikes/s4-ui/README.md`.
- Both agencies render on the web renderer and the Expo renderer (react-native-web) at 360, 700, 1000, 1400 and
  1800 px: 80/80 screens, no console error, no horizontal scroll.
- Same accessibility tree (roles, names, states and all visible text) on both renderers: 24/24 screen × width pairs,
  plus 16/16 against the real Metro web export. The test found three real native defects (lost disabled state,
  missing banner, root width under the Expo page shell).
- 320 px reflow: every route of every role set of both tenants, both renderers, 0 horizontal scroll.
- 1,840 screen documents compiled in about 0.6 s (about 0.35 ms each); largest 2.2 KB gzipped (cap 32 KB, checked
  as the worst case over role set × size class × client × locale).
- Security: every command, query, data source, route and plugin reference in every document (every role subset ×
  route × size class × client build, rules kept and stripped) is allowed by an independent, hand-written oracle;
  0 violations on the real configs and on an adversarial overlay (repeat, tabs, fallbacks, plugin blocks, screen
  variants, nav links). Mutation checks prove the test can fail (pruning off: 365,000 violations).
- Old Android build (no calendar, table@1, form@1): 239 replacements by downgrade, node fallback or update notice,
  0 unsupported blocks sent, no newer-block bindings in the fallback; a build below the tenant minimum gets
  `client.version_below_min`.
- Validator rejects 17 broken configs with reason codes (ADR 024).
- Review: 8 findings fixed generically, each with a check that failed before the fix (`docs/lessons.md` S5–S7,
  S19, S20, C4, C5).
- Stubbed: Cedar answers (JSON fixture), data, calendar drag, form submit and validation, rendering of plugin
  actions and blocks, native device builds.
- For ADR 012: keep model B, and write down four rules. (1) `at:` overrides apply to the named size class only;
  per-class values (`span`, `views`, `columns`) cascade mobile first. (2) Visibility is compile-time (`principal`,
  `client`) except on actions and form fields; client-time roots elsewhere are a validation error, never dropped;
  screen-variant `when` is selection, not access. (3) Link-target pruning: a route is kept only if its page shows
  the principal something access-controlled. (4) Access pruning is a deny-by-default walk over typed refs declared
  in each block's props schema (plugin blocks included), run on what is actually sent, fallbacks included.

## S5. WASM plugin sandbox (ADR 009, ADR 022)

**Question:** can agency-specific logic run as WASM components on synchronous hooks, with declared scopes and hard
per-call limits, cheaply enough for a matching score over 10,000 candidates?

**Setup:** wasmtime with the component model and a narrow WIT world (`spikes/s5-wasm/wit/plugin.wit`): a query port
that applies the tenant and a Cedar decision, emit event, log. Manifests declare hooks, scopes (`read:occurrences`,
`emit:events`, `score:matching`), WASI (none by default) and limits. Three plugins: a pure score function, an event
handler (read one record, emit one event), a hostile plugin (loop, memory bomb, cross-tenant read, undeclared host
calls, huge output, floods, panic).

**Success criteria:**
- Every hostile case stops with a stable reason code and the host keeps serving other calls, also under concurrency.
- A plugin running for tenant A never sees tenant B; inside A it sees what the acting user may see.
- Per-call overhead (fresh instance + call) measured with and without instance pooling, p50/p95 over 10k calls.
- Score function throughput at 10,000 candidates (ADR 022's open question).
- Versions pinned per tenant (version + digest); upgrade and rollback without restart.

**Result (26 Nov 2026, revised after review): passed.** Every attack contained with a reason code
(`plugin.fuel_exhausted` in 1 ms, `plugin.memory_limit`, `plugin.scope_denied`, `plugin.import_denied` at load,
`plugin.output_too_large` before any host copy, `plugin.version_exists`, ...), host keeps serving; 0 cross-tenant rows;
per call 12 µs p50 / 16 µs p95 with pooling (16 / 21 µs without); score over 10,000 candidates 0.66 ms p50 /
0.69 ms p95 in one batched call. ADR 009 confirmed with rules; ADR 022's ranking cost
is not a blocker if the hook is batched. See `spikes/s5-wasm/RESULTS.md`.

## S7. Identity (ADR 006)

**Question:** with personal accounts in one platform organisation and agency-owned organisations only for agencies
that bring their own SSO, does self-hosted Zitadel give us multi-agency accounts, federated staff logins and tenant
discovery before login, and can the kernel own the tenant decision, profile and guest principals and revocation?

**Setup:** Zitadel v4.20.6 + Postgres 17 in Docker, a mock agency SSO (mock-oauth2-server) federated into one
agency-owned organisation, everything configured through the Zitadel APIs by an idempotent script. A small
token-exchange service verifies Zitadel tokens (JWKS), maps account → Party per tenant and issues the app's
short-lived session token (account, tenant, party, acting-for) that a TenantTx consumes. Headless Playwright drives
the hosted login.

**Flows:** (a) one account in two agencies, switcher, per-tenant tokens, no leaks; (b) federated staff login linked to
a Party; (c) discovery from invitation link, custom domain, agency code and remembered choice, with branding;
(d) child profile session with server-checked PIN, lockout after 5 tries for that profile only; (e) guest token scoped
to one record, expiring; (f) end-dated membership refuses the next exchange with a reason code, existing session cut
within its lifetime; (g) a phone-only account has no email contact point and messaging never uses login identifiers.

**Result (26 Nov 2026):** 7 of 7 flows pass; exchange 4.3 ms p50; Zitadel under 140 MiB. ADR 006 confirmed with
amendments (hosted-login branding is per organisation, Zitadel requires an email per user, SSRF deny list for agency
IdPs, revocation at the exchange). Details: `spikes/s7-identity/RESULTS.md`.

## S8. Metrics catalogue (ADR 025, amends 013)

**Question:** can every KPI have exactly one definition that compiles both to the app's tile query (kernel tenant
transaction, RLS, Cedar residual) and to analytics views for BI tools, with numbers proven equal?

**Setup:** `spikes/s8-metrics/` (Rust: reuses the kernel's catalog, access engine and SQL lint). Six KPIs of a
tutoring agency as YAML (active learners, sessions held vs planned, attendance rate, hours per tutor, unassigned
learners, report completion). Slice-1 schema plus a spike-local `parties` table, three tenants in three zones,
synthetic parties, substitutes, missing reports, sessions across local midnight. An independent oracle (CEL
interpreter, row by row).

**Success criteria:**
- Parity: app = BI view = oracle for every tenant × metric × grain and declared dimension.
- Scope: a coordinator's metric counts only their sites, on both sides; BI roles see only their tenant.
- Mutation: removing the view's exclusion (and the other walls) makes the tests fail.

**Result (26 Nov 2026): passed.** 126 parity comparisons and 252 scope comparisons, 0 mismatches; every mutation
caught (synthetic exclusion, UTC buckets, excluded states, BI tenant mapping, app residual, three-valued `!=`).
Review round: 11 of 12 findings fixed with checks (hostile strings, tenant placement, two BI walls without
BYPASSRLS, fingerprint over compiled SQL and pack metadata, attribute map, nullable measures, synthetic refs); the
single residual translator waits on a kernel API change (held equal by a differential check).
Analytics runs first as views on a Postgres read replica (free), DuckDB follows (ADR 013). See
`spikes/s8-metrics/RESULTS.md`.

## S9. Own login UI on Zitadel's session API (ADR 006)

**Question:** S7 found Zitadel's hosted login branded per organisation only. Can our own login UI, on Zitadel's v2
session, user, OIDC and IdP intent APIs, brand every step per agency (two agencies sharing the platform
organisation), with CSRF, browser-bound state, rate limits, no user enumeration, lockout, no tokens in URLs or pages,
a strict CSP and reason codes, and end in the OIDC flow S7's token exchange accepts?

**Setup:** Zitadel v4.20.6 release binary and Postgres 16 from apt (no container image could be pulled and
Postgres 17 is not in the machine's apt sources), the app's Login V2 base URI pointing at our UI (TypeScript on
Node's `node:http`, one 2.7 kB script for WebAuthn), an app that reuses S7's token checks verbatim, a mock agency SSO
per agency, Playwright with a virtual authenticator. Everything configured through Zitadel's APIs.

**Flows (both agencies):** discovery by invitation, custom domain, agency code and remembered choice; user name or
email + password; TOTP login and enrolment; passkey registration and login; reset by a captured email or SMS code;
agency SSO through the intent API; every page checked for the agency's logo, colours and name.

**Result (26 Nov 2026, after review round 1):** 67 of 67 tests pass at both agencies; 31 of 31 protections removed one at a time made their test fail (plus 5 of 5 hygiene checks, counted apart). Review round 1 added a per-flow lock, allowed steps, a finish gate on Zitadel's session, second factors from the login policy, and enumeration and rate-limit fixes. Password login 1.4 s end to end (0.9 s is Zitadel's password hash), passkey and TOTP steps under 0.11 s, SSO 0.36 s; the only script is 1.2 kB gzipped. Zitadel's session API enumerates accounts by itself (timing and errors); the UI hides it on every step. Verdict: build our own login UI; ADR 006 changes proposed (tenant in the redirect URI, recovery messages sent by us, login walls with their checks, one login host). Details: `spikes/s9-login/RESULTS.md`.

## After the spikes

Update ADRs 003, 004 and 016, then start the Rust workspace skeleton (`kernel-api`, `kernel`, one module, one adapter)
with the architecture checks in CI from the first commit.
