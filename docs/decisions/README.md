# Decision records

Format: context, decision, alternatives, consequences, enforcement. Decided by the lead architect (26 Nov 2026); **proposed** means a spike must confirm it.

| # | Decision | Status |
|---|---|---|
| [001](001-rust-modular-monolith.md) | Rust modular monolith for the core | accepted |
| [002](002-postgres-only.md) | PostgreSQL as the only operational database at first | accepted |
| [003](003-tenancy-rls-placement.md) | Shared tables with row-level security, one kernel door, fail-closed tenant context; placement per tenant | accepted (revised after S1; platform transaction 21 Dec, ADR 029) |
| [004](004-cedar-access.md) | Cedar policy language for permissions; roles as tenant data; list filtering by typed partial evaluation | accepted (confirmed by S2) |
| [005](005-relationships-in-postgres.md) | Relationship and org-tree facts in Postgres first | accepted |
| [006](006-zitadel-identity.md) | Zitadel for identity; personal accounts in one platform organisation; API only, never patched | accepted, revised 26 Nov, amended 27 Nov and 21 Dec (operators, ADR 029) |
| [007](007-outbox-nats.md) | Transactional outbox to NATS JetStream for events | accepted |
| [008](008-restate-durable.md) | Restate for durable workflows and automation timers | accepted |
| [009](009-wasm-plugins.md) | WASM plugins with declared scopes and limits | accepted (confirmed by S5) |
| [010](010-capability-ports.md) | Capabilities as versioned ports with provider adapters | accepted |
| [011](011-config-overlays.md) | Agency config as overlays on immutable ids | accepted |
| [012](012-server-driven-ui.md) | Server-driven UI: block tree of layout primitives, compiled per tenant | accepted, revised 26 Nov |
| [013](013-duckdb-analytics.md) | DuckDB on Parquet as the per-tenant analytics copy | accepted |
| [014](014-fitness-functions.md) | Architecture rules as automated fitness functions | accepted |
| [015](015-cel-rules-language.md) | CEL as the single rules expression language | accepted |
| [016](016-offline-sync.md) | Offline sync: PowerSync by default, decided by spike | proposed |
| [017](017-reuse-commodities.md) | Reuse commodity components | accepted |
| [018](018-domain-model.md) | Universal service-agency domain model | accepted |
| [019](019-industry-packs.md) | Industry packs as bundles on the core model | accepted |
| [020](020-no-hard-coding.md) | The core never knows an agency | accepted |
| [021](021-periods-campaigns.md) | Periods and campaigns are core concepts | accepted |
| [022](022-matching-proposals.md) | Matching produces proposals, people decide | accepted (cost checked by S5) |
| [023](023-testability.md) | Testability is an architecture rule (clock, capture, seeding, scope tests) | accepted |
| [024](024-declared-config-and-reasons.md) | Every config key and every refusal is declared | accepted |
| [025](025-metrics-catalogue.md) | Metrics catalogue: one definition per KPI, compiled to app tiles and analytics views, parity-tested | accepted (confirmed by S8), amended 22 Dec |
| [026](026-edge-limits.md) | Rate and body limits at the edge, per actor and per tenant, by request class | accepted |
| [027](027-hosting-topology.md) | Hosting: packed containers on a managed PaaS, Cloudflare at the edge, Zitadel Cloud then self-hosted | accepted |
| [028](028-flow-v2.md) | Flow v2: every change lands through our own queue; two-speed CI; reviewer App; only the queue pushes to main | accepted |
| [029](029-platform-operator-console.md) | Platform operator and config console: own identity, no RLS bypass, support grants, one audit table, platform values in the database, tenant config versions | proposed |
| [030](030-tenant-screen-overlays.md) | Tenant screen overlays: label overrides per language, hide and partial order by id, applied server-side after Cedar field pruning, draft and publish | proposed |
| [031](031-files.md) | Files: bytes in Postgres under RLS behind a port, a `file` field type with declared limits and sniffed types, read through the owning record, no public URL | proposed |
| [032](032-onboarding-steps.md) | Onboarding steps: declared per audience, status derived, done only by the right person | proposed |
| [033](033-form-rules.md) | Form rules: visible, required and read-only declared once on the entity, checked by the server, read by the form; a hidden value is cleared, kept or refused; rules an agency writes only narrow the pack's | proposed |
| [034](034-tenant-secrets.md) | Tenant secrets: AES-256-GCM sealed in a kernel table under RLS, bound to tenant and name, write only through the edge, opened only by an adapter at use, keys from the deployment | proposed |
| [035](035-field-choice-sources.md) | Field choices: one declared source per field (fixed list, records, connector), id saved with a fixed code beside it, server-checked dependent filters, copies through a closed list of operations | proposed |
| [036](036-popups.md) | Popups declared as data: the server picks one for the caller by moment, audience and condition under their own view; closing is stored per person | proposed |
| [037](037-provider-connections.md) | Provider connections: one row per tenant and kind with a declared provider and state, one `Connections` port for adapters, person tokens in a separate sealed store, one conformance suite | proposed |
| [038](038-tenant-fields.md) | Fields a tenant adds: definitions as records, values in a table of their own, one `x.<code>` name everywhere, private to staff until a role is given, archived never deleted | proposed |
| [039](039-agency-filters.md) | Filters an agency adds: from the catalogue the server computes, stored by id in the screen document, values and counts under the reader's rights, a locked filter is never an access rule | proposed |
| [040](040-call-shell.md) | The call shell: one call per tab, held at the root beside the app, outlives page changes; only leaving ends it | proposed |
| [041](041-crm-sync.md) | Sync to an outside CRM: one way, a closed list of fields, sensitive ones confirmed by name on the server, one gate, a removal kept until accepted | proposed |
| [042](042-assisted-access.md) | Assisted access: staff see a person's view, read-only, short and logged, with that person's own yes; never a minor's | proposed |
| [044](044-training-platform.md) | Training platform: enrolled out with the least it needs, completed in by one signed message, one onboarding step unlocked once | proposed |
| [045](045-push-devices.md) | Push notifications: a device registers itself for its signed-in person, one token one person, the most recently seen device gets the message, Firebase and a simulator as providers | proposed |
| [046](046-following-fields.md) | A field that starts from, or follows, a related record while a condition holds: the server writes the copy, its readers alone learn of it | proposed |
| [047](047-command-checks.md) | Command checks: module code a blueprint command declares, run on every path in the command's own transaction, reading as the module's declared principal only; first, a move onto a closed day | proposed |
| [043](043-learning-content.md) | Learning content of an outside platform: a short-lived link to the page of the class, for the roles an agency chose; the platform learns the page alone | proposed |
| [049](049-calendar-sync.md) | Sessions in a person's own calendar: one way, their own sessions only, the least shown, read afresh each round, removed when access goes | proposed |
| [048](048-erase-a-person.md) | Erasing a person: rows stay and are emptied in place, every blueprint says what goes and the loader refuses silence, a request with a wait, one queue, periods an agency sets | proposed |
| [051](051-series-leave-a-control-out.md) | A chart series leaves a control out, or names its own date: declared in the page, never silent; its legend says so | proposed |
| [052](052-agency-layer.md) | An agency's own behaviour without a release: the pack's table plus the agency's difference by id, each table opening only what it declares, one draft, preview, publish and restore path; messages first | proposed |
| [053](053-agency-roles.md) | Roles an agency makes: one pack role as the base and ceiling, the rights it keeps, compiled to permits of its own; a list that limits counts it as its base, a list that gives only by its own name | proposed |
| [054](054-stage-of-a-person.md) | The stage of a person: the first case that holds, worked out by the kernel from their records, stored, internal; it writes the status only where the agency says so | proposed |
