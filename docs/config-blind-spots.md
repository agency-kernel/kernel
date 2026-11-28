# Configuration blind spots

Source: a read-only audit (26 Nov 2026) of the configuration of an existing product of the target kind (roles and
permission tables, status lists and transitions, reference data, schedules, notification and integration settings,
per-client settings, operations and reporting config), compared with the ADRs. Secret values were never opened.
Only the generic result is kept. Complements `docs/feature-gaps.md`.

## 1. Comparison with the new platform design (generic wording)

Legend: COVERED = the design handles it as written; AWKWARD = possible but not stated, or needs a workaround;
GAP = nothing in the design. Items already in `feature-gaps.md` are referenced by number and not re-scored.

### 1.1 Roles, permissions, scoping
| Item | Status | Reason |
|---|---|---|
| Roles as tenant data, role groups with display attributes | COVERED | ADR 004 roles as tenant data; groups = labels/tokens in pack |
| Role code combining persona and line of business | AWKWARD | Design separates Membership (OrgUnit) from role, but line-of-business context is feature-gaps #94; risk of re-creating "role_x_mode" codes if packs are not told to model persona and programme as two dimensions |
| Element-level can_view / can_edit / can_customize | COVERED | UI 4.1 (UI never widens access) + user customisation as overlay at user level |
| Scope vocabulary incl. "own + unassigned pool" and "my team's files" | COVERED | Cedar conditions on relationship/org closure (ADR 004/005) |
| Read scope ≠ write scope per role | COVERED | Separate Cedar actions |
| Scope "matches my specialties" (attribute match across qualifications) | COVERED | Cedar attribute condition on Qualification |
| User-level toggle of a rule the tenant allows (allow_user_toggle) | AWKWARD | Overlay chain stops at team; no "user may opt in/out of this rule" level with a tenant-set permission to toggle |
| Hard-coded role literals in code | COVERED | ADR 020 + fitness functions |

### 1.2 Enums and state machines
| Item | Status | Reason |
|---|---|---|
| States and transitions as data | COVERED | Blueprint state machines (DM §1.7, ADR 018) |
| **Transitions allowed per trigger kind** (user command, timer, provider webhook, another record's state, reconciliation) | GAP | Design says "who can move them" (roles), nothing about non-human causes or recording the cause |
| **Different lifecycle for subtypes of one entity** (remote vs on-site, meeting vs lesson) | GAP | One state machine per entity; no discriminator-selected lifecycle variant |
| Status computed on read (not stored) | — | feature-gaps #17/#58 |
| Nightly reconciliation of derived states | AWKWARD | Derived state is #17; a reconciler with dry-run and diff report is not designed (see 4.8) |
| Enum values with legacy aliases (M/F/O vs male/female/other) | AWKWARD | Immutable ids + labels exist; no alias/import-mapping table for incoming legacy codes |
| Reason lists with labels (archive, end of pair, cancellation) | COVERED | Pack enumerations + translation keys |
| Columns that exist without any UI or consumer | GAP | No check that a declared field, setting or parameter is used (see 4.1) |

### 1.3 Reference data
| Item | Status | Reason |
|---|---|---|
| School years, terms, "current" period | COVERED | ADR 021 periods |
| Holidays, vacation zones per region | COVERED | Calendar down the org tree |
| Levels, subjects, specialties per site, catalog options | COVERED | Blueprint entities + overlays (#79) |
| Allowed-combination matrix (service sub-type x territory x registration type) | AWKWARD | Service catalogue + OrgUnit exist; "which service variants are offered where" is not stated (overlay per OrgUnit on Service availability) |
| Per-period targets (objective per site per year) | AWKWARD | No target/goal-at-org-level concept (Goal is per Engagement) |
| Who edits reference data (admin screen vs migration) | COVERED | Studio + config lifecycle |

### 1.4 Time
| Item | Status | Reason |
|---|---|---|
| Fixed zone in jobs | COVERED | ADR 020 + ADR 008 wall-clock timers in a zone |
| Polling sweeps every N seconds for reminders | COVERED | Durable timers replace sweeps (ADR 008) |
| Fixed calendar-date jobs (mid-term, year-end) | COVERED | ADR 021 period milestones / campaigns |
| Offsets H-24, H-1, H+5, join windows as parameters | COVERED | Flow/blueprint parameters (ADR 020) |
| **Per-flow kill switch and dry-run in production** | GAP | Flow on/off per tenant exists (#69); no platform-wide incident switch per flow type, no shadow run (see 4.8) |
| Multi-instance claim / drain on deploy | COVERED | Restate + outbox |
| Retention / purge jobs | — | feature-gaps #98 |
| Day boundary for "today" in KPIs and derived statuses | AWKWARD | Instants + zone per occurrence exist; the zone that defines a tenant-wide day for metrics is not declared (see 4.4) |

### 1.5 Notifications
| Item | Status | Reason |
|---|---|---|
| Event → recipients routing as data | COVERED | Flow recipients relative to record (#67) |
| Staff copy of a family notification | COVERED | Extra recipient set in the flow |
| **Link target per recipient audience** (staff app vs member app vs mobile) | AWKWARD | Deep links exist for in-app; no "app surface per audience" registry used when rendering email/SMS links |
| Templates authored inside the provider, mapped key → provider id per tenant and env | AWKWARD | Design renders its own templates; if a tenant insists on provider-authored templates, there is no binding table, preview or test |
| **Synthetic login identifiers never used as addresses** | GAP | See 4.6 |
| In-app notification with dedupe key and read state | — | feature-gaps #68 |
| User preferences | COVERED | Preference centre (gaps list) |
| SMS default region for parsing | COVERED | Tenant country setting (ADR 020) |

### 1.6 Integrations
| Item | Status | Reason |
|---|---|---|
| Identity, video, email, SMS, calendar, CRM, learning, AI, monitoring as ports | COVERED | ADR 010 (CRM #72, learning #24, AI #66 already listed) |
| Provider selection per env (log / real) | COVERED | ADR 023 channel capture |
| AI assistant settings (model, temperature, token cap, weak-answer threshold) | AWKWARD | AI port not designed (#66); its parameters must be per tenant, versioned and budgeted |
| Secrets via vault reference | COVERED | ADR 010 vault references |
| Own signed tokens for invitations and meeting access | COVERED | Feature-gaps #5/#6 already cover token types |

### 1.7 Per-tenant settings, flags, branding, clients
| Item | Status | Reason |
|---|---|---|
| Key/value tenant settings, feature flags, rules with overrides | COVERED | Overlays + flags (gaps list) — but see 4.1 for consumption |
| Runtime branding, themes, media | COVERED | UI 2.1 tokens per agency |
| Languages per tenant | COVERED | Translation keys |
| **Tenant resolution in a shared app / one account in several tenants** | GAP | See 4.5 |
| Tenant id and line of business at build time | COVERED | Server-driven UI + runtime tenant (ADR 012) |
| **Native permissions and store declarations per module in a shared binary** | GAP | See 4.10 |
| **Minimum supported app version / forced update** | GAP | Capability negotiation renders fallbacks, never blocks an unsafe version (see 4.10) |
| Error copy keyed on message text | GAP | See 4.9 |

### 1.8 Infra and ops
| Item | Status | Reason |
|---|---|---|
| Environments, promotion, restore and failover drills | COVERED | Topology |
| Expand → migrate → contract, bounded migrations | AWKWARD | "Additive-only migrations" stated; fan-out across placements (shared + own schemas/DBs) with version skew and per-placement backfill jobs is not designed |
| Backup before deploy | COVERED | PITR + WAL archive |
| Alert catalogue by severity | AWKWARD | Monitoring list exists; no per-tenant SLO/alert routing (which agency is affected) and no severity map |
| **Rate limiting keyed on IP; IP ban on 4xx; bypass by IP list** | AWKWARD | Gateway "rate-limits" without key choice; many users behind one public IP (school, care home, office) get throttled or banned together (see 3.11) |
| CORS from env, upload limits, page size | COVERED | Files kernel service; tenant domains (white-label) |

### 1.9 Reporting
| Item | Status | Reason |
|---|---|---|
| Separate analytics copy, read replica | COVERED | ADR 013, topology |
| **One definition per metric for tiles and analytics** | GAP | See 4.4 |
| Filters by label instead of id | AWKWARD | Immutable ids are a core rule, but ADR 013's semantic layer does not say it is keyed by ids |
| Reporting only in production | COVERED | Per-tenant analytics in every env |

### 1.10 Validation
| Item | Status | Reason |
|---|---|---|
| Lengths, bounds, file limits as data | COVERED | Blueprint field types + CEL + files service |
| Same limit declared twice (DTO and column) | COVERED | One manifest generates migrations, API types, UI |
| Partial masking (truncated name) | COVERED | Field policy "shown / masked / hidden" (architecture, UI 388) |
| Allowed values for durations {3, 6, 12} | COVERED | Enum fields |

### 1.11 Other findings not in feature-gaps
| Item | Status | Reason |
|---|---|---|
| **Test and demo people inside production tenants** | GAP | ADR 023 covers non-production only (see 4.7) |
| Rate-limit key and shared-IP populations | AWKWARD | Key by principal + tenant after auth; IP only before auth; never count 401/403 |

---

## 2. Top 10 new blind spots (not in feature-gaps.md)

### 2.1 Declared configuration that nothing consumes, and business rules in the wrong layer
**Seen:** three generic config tables (settings, flags, rules with per-tenant and per-user overrides) and 8 of 11
per-tenant scheduling knobs had no reader; meanwhile thresholds and job switches lived in environment variables.
**Change:** a **config key registry**: every parameter, flag, setting and blueprint field declares its owner module,
type, default, allowed scope levels (platform / environment / pack / tenant / OrgUnit / user) and at least one
consumer (flow, rule, query, UI block, code path). Fitness functions fail the build on a declared key with no
consumer, a read of an undeclared key, or a business parameter read from the process environment. Studio shows
"used by" for every key and hides dead ones.
**ADR:** amend 020 (environment variables are for infrastructure only), 014 (two new checks), 011 (scope levels incl.
user, with "tenant allows user toggle").

### 2.2 Transitions depend on their cause
**Seen:** the same from → to is allowed for a timer or a provider webhook but not for a user (and vice versa); the
history stores the trigger.
**Change:** each transition declares `by:` one or more of `command:<action>`, `timer:<id>`, `event:<type>` (provider
webhook normalised by a port), `flow:<id>`, `reconcile`. Non-human causes run as **system principals** with their own
Cedar policies (a timer may close, never reopen). The Trail stores the cause kind and id with every transition.
**ADR:** amend 018 (state machine schema), 004 (system principals), 008 (timers act as a principal).

### 2.3 One entity, several lifecycles
**Seen:** sessions follow three different status engines depending on type x delivery mode (video presence, recruitment
meeting, on-site by clock); report workflows differ by report type.
**Change:** a blueprint may declare **lifecycle variants** selected by a CEL discriminator over immutable-at-creation
fields; states share ids where meaning is shared so lists and KPIs can span variants; changing a record's
discriminator is a declared migration command, not an edit. Config tests check every variant has no dead end.
**ADR:** amend 018 and 011 (variants are overlayable), 015 (discriminator expressions).

### 2.4 A metric must have exactly one definition
**Seen:** the dashboard tool re-implemented "assignable", "active population" and "engagement ended" in SQL, with a
fixed zone for "today"; numbers drifted from the app's cards; each fix shipped as two coordinated migrations; filters
used labels.
**Change:** a **metrics catalogue** in the manifest: each metric is declared once (typed query or CEL over blueprint
fields, grain, day-boundary zone rule, filters by id), compiled both to the operational query used by tiles and to the
analytics engine; a parity test runs each metric on both engines on golden tenants and fails on any difference.
**ADR:** amend 013 (semantic layer = the metrics catalogue, id-keyed), 012 / UI 2.7 (tiles reference metric ids, not
ad-hoc queries), 014 (parity check).

### 2.5 Tenant resolution and multi-tenant accounts in a shared app
**Seen:** tenant fixed at build time; one bundle per line of business. The new design plans "one branded app first" and
"one Account, several Parties", but ADR 006 puts each tenant in its own identity organisation.
**Change:** declare **tenant discovery** (custom domain, invitation link, agency code, or the account's memberships
after a neutral login), how login branding is chosen before the tenant is known, a tenant switcher with per-tenant
session tokens, push tokens registered per (device, account) and messages tagged with tenant so inbox, badge and
branding match, and sign-out per tenant vs global. Spike: one account in two identity organisations.
**ADR:** amend 006 (cross-organisation accounts), 003 (tenant context from token, never from the client's choice
alone), 012 (shell before tenant).

### 2.6 Login identifiers are not contact points
**Seen:** the identity provider needed an email, so children and phone-only users got synthetic addresses; a helper
had to filter them before every send; a backfill mislabelled the primary contact kind for phone sign-ups.
**Change:** the Account's login identifiers live only in identity; messaging resolves recipients **only** from
verified ContactPoints with a purpose; a Party with no reachable ContactPoint routes to its guardian Relationship or to
nobody, by flow rule; a fitness check forbids reading identity login fields in messaging or CRM adapters.
**ADR:** amend 006 and 018 (Account vs ContactPoint rule), 010 (messaging port contract).

### 2.7 Synthetic people in production
**Seen:** test and demo accounts live in pre-production and production, are cleaned up by ad-hoc tooling and are
counted in reports.
**Change:** a **synthetic flag** on Party and Account, set only through an audited privileged command; synthetic
records are excluded from metrics, billing, claims and CRM sync, and their messages go to channel capture even in
production; purge is an authenticated, audited command scoped to synthetic records only.
**ADR:** extend 023 to production; amend 013 (exclusion in the metrics catalogue), 010 (adapters honour the flag).

### 2.8 Safe rollout of automations in production
**Seen:** one env switch per job, dry-run flags for a reconciliation job, a nightly job that repairs derived
statuses.
**Change:** flow versions get a **shadow** state between staging and live: they run on live events, record the
transitions and messages they would have produced, and change nothing; Studio shows the would-send list. A
**platform incident switch** pauses one flow type across all tenants, with queued work held, not dropped.
Reconcilers are declared flows that produce a diff, run in dry-run first, then apply.
**ADR:** amend 008 (version states incl. shadow; pause semantics), 011 (config lifecycle).

### 2.9 Stable refusal codes
**Seen:** ~415 free-text exceptions vs ~38 codes; the web client maps backend errors by regex on message text, so a
wording change breaks the client's copy.
**Change:** every CEL validation, transition guard, booking rule and policy denial declares a **reason code**, a
translation key and typed parameters; the API answers with a problem document carrying the code; clients render by
code only; a fitness check rejects a refusal without a code and a client that inspects message text.
**ADR:** amend 015 (rules carry codes), 004 (denial reason), 012 (error block from code).

### 2.10 Shared binary vs per-tenant modules
**Seen:** native permissions (camera, mic, background audio), store declarations and stripped OS permissions are fixed
per binary; programme-specific builds; no minimum version or forced update.
**Change:** a **binary capability manifest** per app build (native blocks, OS permissions, store declarations,
version); a module can be switched on for a tenant only if the tenant's app binary declares what it needs (otherwise
Studio refuses and offers web fallback); a **minimum supported version** per platform and per tenant, enforced by the
API (block with an update screen) for security fixes, separate from rendering fallbacks.
**ADR:** amend 012 (client manifest + min version), 019 (packs declare native needs).

**Next tier (also new):** rate-limit keying for shared-IP populations and test bypass by signed token, not IP list
(architecture gateway; ADR 003 or a new edge ADR); link target per audience in outbound messages (ADR 010 messaging);
provider-authored template bindings with preview and env mapping (ADR 010); service-availability matrix per OrgUnit
(ADR 018); targets per OrgUnit per Period (ADR 021); enum import aliases for legacy codes (ADR 011); migration fan-out
across placements with skew rules (ADR 003); AI port parameters per tenant with budgets (new ADR with #66).

---

## 3. Configuration the new platform must make declarative (manifest / blueprint keys)

Each line: what the source product hard-codes → manifest key family.

**Access**
- Role codes and role → group mapping, group label/icon/colour/order → `access.roles[]`, `access.role_groups[]`.
- Persona and line of business as two dimensions, not one code → `access.roles[].applies_to.lines[]`.
- Scope vocabulary (unrestricted, site, programme, region, managed-by, managed-by-or-unassigned, team, assignment,
  qualification match) → `access.scopes[]` compiled to Cedar.
- Read vs write scope per role per entity → `access.policies[]` per action.
- Which rules a user may toggle → `config.keys[].scopes: [tenant, user]` + `user_toggle: allowed_by_tenant`.

**Lifecycles**
- Status lists and transitions for occurrences, reports, sites, engagements, onboarding files →
  `blueprints.<entity>.lifecycle.states[]`, `.transitions[]`.
- Transition cause → `.transitions[].by: [command|timer|event|flow|reconcile]`.
- Lifecycle variants by type x mode → `.lifecycles[]` with `when:` (CEL discriminator).
- Computed-on-read statuses → `.derived_states[]` (see feature-gaps #17) with materialisation timer.
- Reason lists (archive, end of engagement, cancellation, absence justification) → `enums.<name>` with labels and
  `aliases[]` for imports.

**Reference data**
- Periods and terms, "current", per-site objectives → `periods`, `targets[]` (OrgUnit x Period x metric).
- Holidays, vacation zones → `calendars[]`.
- Levels, subjects, specialties, catalog options, rooms → pack entities + seed sets `seeds/<name>`.
- Service variants offered per OrgUnit → `services[].offered_in[]` overlay.

**Time and automation**
- Time zone of every job, day boundary for metrics → tenant/OrgUnit `settings.time_zone`, `metrics[].day_zone`.
- Reminder offsets (H-24, H-1, H+5, +24 h, +96 h), join windows, next-occurrence windows, report deadlines,
  auto-close delay → `flows.<id>.params`.
- Thresholds (minimum present sessions, presence rule, alert session types) → `flows.<id>.params` or `rules[]`.
- Recurring jobs (recomputes, reconciliations, provisioning, period milestones) → `flows[]` with `schedule:`
  (zone-aware) and `mode: shadow|live`.
- Per-flow on/off and incident pause → `flows.<id>.enabled` (tenant) + platform `ops.paused_flows[]`.
- Calendar reminder presets → `settings.calendar.reminder_presets[]`.

**Messaging**
- Event → template → recipients → channels (20+ routings) → `flows[].steps[].send{template, recipients, channels}`.
- Staff copies → recipient sets in the same step.
- Link target per audience → `surfaces[]` (app per audience) used by link helpers.
- Provider template ids per tenant and environment → `bindings.messaging.templates{key: external_id}` per env.
- Default phone region → tenant `settings.country`.
- Login identifiers excluded from messaging → kernel rule, not config (fitness check).

**Integrations**
- Provider choice per capability per env, secrets by vault ref → `bindings.<port>{provider, vault_ref}` per env.
- AI assistant model, temperature, token cap, confidence threshold, budget → `bindings.ai.params`.
- External learning platforms per line of business → `bindings.learning[]` per programme.

**Clients and tenant**
- Tenant and line of business (today build-time) → runtime tenant discovery `tenancy.discovery{domains, codes,
  invite}`.
- Branding, themes, logos, languages → `ui.theme.overlay`, `i18n.languages`.
- Interface elements per role (cards, tables, widths, order) → `ui.screens`, `ui.pages` (ADR 012).
- Error copy → `i18n.errors.<reason_code>`.
- App binary: native blocks, OS permissions, store declarations, min supported version →
  `clients.<app>.manifest`, `clients.<app>.min_version` (per tenant override).

**Ops and limits**
- Rate limits (per principal, per tenant, sensitive routes), pre-auth IP limits, test bypass by signed token →
  `edge.rate_limits[]`.
- CORS origins → derived from tenant domains, not env.
- Upload limits and types per field → `blueprints.<entity>.fields[].file{max_mb, types[]}`.
- Max lengths, numeric bounds, page size → field types and `api.page_size_max`.
- Synthetic records → `party.synthetic` (privileged), excluded by kernel in metrics, billing, CRM.

**Reporting**
- KPI definitions (population, assignable, active, funnel, segments, renewal counts) → `metrics[]` keyed by ids,
  compiled to tiles and analytics, with parity tests.

## 4. Schema audit of an existing back end (26 Nov 2026)

Read-only review of the data model of an existing tutoring platform (about 120 tables, 380 migrations, about 30
places where configuration lives, of which a third is free JSON; about 45 closed value lists that exist only in
code; role names repeated as string literals in hundreds of places). What our design did not yet cover:

| # | What the existing system does | Generic rule for our platform |
|---|---|---|
| N1 | Behaviour of a service type (counts in KPIs, report required, exempt from a site or minimum-participant rule, which roles may run it) lives in code lists | A Service declares **named behaviour flags** in its blueprint; kernel rules and metrics read flags, never type names |
| N2 | One person carries several independent statuses at once (account, platform onboarding, situation, renewal answer) | An entity may have **several lifecycle axes**; a composite status is a declared CEL view over them |
| N3 | The status vocabulary depends on the person's role family | Lifecycle **variants keyed on membership kind**, with a remap command when the kind changes |
| N4 | Names and labels copied onto other rows (ids next to names) and left to drift | Copies are declared **`derived_from` read-model columns** kept by the kernel; a fitness check refuses undeclared copies |
| N5 | Per-person capabilities granted outside roles | **Capability grants** on the membership: effective-dated, audited, readable by access policies |
| N6 | Config rows target mode and client platform, not only role | Every overlay target accepts a closed **`applies_when`** (programme, mode, platform, audience) |
| N7 | Attributes imported from public registries with value, year and source | A **`sourced_value`** field type and a registry port with a sync report |
| N8 | A cost plan stored as untyped JSON whose shape depends on the session type | A typed **internal cost plan** (planned and actual lines) on the occurrence, separate from billing |
| N9 | Closed value lists enforced in three places (database, API, UI) that drift apart | **One manifest generates** the database constraint, the API type and the UI options; a drift test |
| N10 | Subjects classified by keyword lists in code | Classification is an **attribute of the reference-data row** |
| N12 | Several deletion conventions; uniqueness that breaks with soft-deleted rows | **One deletion model**; uniqueness always "among live rows" |
| N13 | Message template variables are untyped | **Typed template variables**, checked against the flow's payload at publish |
| N14 | Template keys duplicated per delivery mode | Templates are **one key with variants** (`applies_when`), never one key per mode |

Most other findings (about 40) were already covered by sections 1–3, the domain model and ADRs 011, 012, 018 and 024.
