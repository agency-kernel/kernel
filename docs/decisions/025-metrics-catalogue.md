# 025. Metrics catalogue: one definition per KPI, compiled to the app and to analytics

- **Status:** accepted (confirmed by spike S8)
- **Date:** 2026-11-26
- **Amended:** 2026-12-27, section 6: ratios of sums and goals
- **Amended:** 2026-12-22, section 6: what the app builds first, and what it replaces in section 1
- **Amends:** 013 (where analytics runs first; the semantic layer is this catalogue)

## Context

A platform of our kind showed the failure this prevents (guards GR1 to GR7, `docs/config-blind-spots.md` §2.4):
the dashboard tool re-implemented app rules ("active", "assignable", "engagement ended") in its own SQL, with one
fixed zone for "today", filters by label, test people counted, broad database rights, and a third copy of the
numbers behind the app's cards. The numbers drifted, and every fix was two coordinated migrations in two code bases.

## Decision

### 1. A metric definition

Each KPI is declared once, in a pack (`metrics/<id>.v<n>.yaml`) or in tenant config (a tenant adds metrics under its
own ids with the same rules; it never edits a pack metric in place). A definition declares:

| Part | What | Checked at load |
|---|---|---|
| `id`, `version`, `owner`, `label` | Stable id, integer version, owning pack or module, i18n key | Strict grammars (`[a-z0-9_]`, `[a-z0-9_.]`, label `metric.<key>`): no definition string reaches SQL unless it passed one or is quoted |
| `population` | An entity of the pack plus a CEL filter (ADR 015) over its fields, its many-to-one refs (`occurrence.status`) and `exists` over its declared relations (`reports.exists(r, r.status == 'signed')`) | Every field exists; every literal is an id from a closed list (lifecycle states, declared lists such as participation roles): never a label or free text (GR2); `null` only on nullable fields; no ordering on nullable fields; unsupported CEL is refused, not guessed |
| `measure` | `count`, `distinct {field}`, `sum {expr, unit, display_scale}` (integer, timestamps read as epoch seconds), `ratio {numerator}` (both counts kept) | Types |
| `per` | Optional key counted inside each bucket ("hours per tutor") | uuid field |
| `time` | Time basis (a timestamp field, own or through a ref) and zone rule (`tenant`: the `tenant.time_zone` config key through its overlays) | Required for any grain but `total` (GR3) |
| `grains` | `day`, `week` (ISO, Monday), `month`, `total` | |
| `dimensions` | Fields it may be cut by | uuid or text fields |
| `exclusions` | Lifecycle states dropped; synthetic parties are always dropped unless `include_synthetic` with a written reason | States exist |
| `access` | Roles that may see it, the Cedar entity whose `view` policies scope its population, and `attrs` (policy attribute → population column) when that entity is not the population's own table | Same table, or every mapped attribute exists with the same type on a non-null column (`metric.policy_entity_mismatch` otherwise); the hierarchy attribute maps to the scope column |

Measures, `per`, the time basis and dimensions are non-null fields; `-` on a nullable field is refused
(`metric.nullable_measure`, `metric.arithmetic_on_nullable`): CEL errors where SQL would skip the row. Refs are
non-null (`metric.nullable_ref`).

**Versions are never rewritten.** A fingerprint is locked per `(id, version)`. It covers the definition (label
included; not owner or description), the compiled SQL of both targets, and the resolved inputs the metric reads and
nothing else: the type, nullability and closed list (lifecycle states, participation roles) of each column it reads
(filter, numerator, measure, `per`, time basis, dimensions, scope and attribute-mapped columns, ref keys, the party
fields of every row it joins, the lifecycle field when it excludes states), the refs and relations it follows, the
access rules it reads (the policy entity, its hierarchy, and the pack's `view` residual for the metric's roles,
probed with every combination of empty and non-empty caller sets (`scope`, `children`, and `units` and `paired`
where the result differs) and hashed in a canonical form: placeholders replaced by their values, AND/OR operands and `=` sides sorted), the synthetic declaration, the
default zone and the compiler version. The policy condition is a fingerprint input: flipping or retargeting a rule
the metric's roles get needs a new version. A metric its roles can never see is refused
(`metric.roles_see_nothing`). So a pack change that changes what a definition means (a new lifecycle state, a
retyped column it reads, a new party field, a changed view rule of its roles) needs a new version, and a pack change
it does not read (a new column on the same table, the kernel's `version` column, a new access attribute or policy
only other roles get) changes no fingerprint. A tenant's own published policy set is the caller's view at run time,
not the definition's. A test holds the read set to every `alias.column` the emitted SQL names.
The lock names its fingerprint scheme (`scheme 2`; a lock without the line is scheme 1). A lock of another scheme is
refused (`metric.lock_scheme_changed`); `emit --relock` rewrites it only when it holds exactly the catalogue's
versions and every entry still matches its definition under the old scheme, so a scheme change never carries a
definition change. A changed definition under the same version is refused
(`metric.changed_without_version`); a locked version cannot disappear (`metric.version_removed`). A new version gets
new views (`m_<id>_v<n>`) beside the old ones until the old version is retired explicitly, so a dashboard never
changes meaning under its users.

### 2. One compiler, two targets

The compiler turns the definition into one typed IR and renders it twice from the same functions:

- **App (tiles, exports).** A parameterised query run in a kernel tenant transaction as the app role: the bound
  `tenant_id = $1` on every tenant table it names (it passes the kernel's SQL lint), RLS as second wall, the zone
  resolved by the config overlays, and the caller's Cedar residual for `view` on the metric's policy entity
  rendered over the population. An unlisted role or a residual shape the compiler cannot translate refuses the
  metric (`metric.not_visible`, `metric.scope_untranslatable`): fail closed.
- **Analytics.** Views over all tenants of one database: private fact views (one row per population row: tenant,
  scope unit, time basis, zone, per key, dimensions, measure input), scoped fact views, and per-grain aggregates
  computed from facts. Distinct counts and ratios are never pre-aggregated and rolled up (they are not additive).
- **Placement (ADR 003).** The private fact view is a `UNION ALL` with one branch per placement schema of the
  database's tenants, each branch keeping only the tenants `tenants` places there. The installer generates it from
  `tenants`; `analytics_private.placements` records what was installed, and a placement check lists tenants the
  installed views have no branch for (a tenant moved after the install is a gap until the views are regenerated).
  A tenant in its **own database** gets the same analytics install in that database (its own replica and BI
  roles); there is no cross-database view.

The app target renders the Cedar residual with the kernel's own renderer, through its public API
(`Residual::to_sql` with an `SqlTarget`: the population's column for each policy attribute, the query's tenant
placeholder, the parameters bound before the residual's). There is no second translator. A differential check
still holds the result to the kernel's list path (for every tenant and coordinator scope, the rows the compiled
residual admits are the rows the list path returns), since the attribute map is the compiler's own.

Mapping a BI role to a tenant is refused while that tenant's placement has no branch in the installed views
(`metric.placement_gap`), or when the tenant is not placed in this database (`metric.unknown_tenant`): the role would
otherwise see an empty dashboard, not an error. An install fails if it leaves a gap.

The SQL is two-valued where a side can be NULL (`IS [NOT] DISTINCT FROM`, `IS [NOT] NULL`), so SQL gives what CEL
gives. Reports and BI never carry their own copy of a rule: a rule they need becomes a metric or a field.

**Parity.** On golden tenants, for every tenant × metric × grain and every declared dimension, the app result, the
BI view result and an independent oracle (the CEL interpreter the app uses for derived status, row by row) are equal.
Mutation checks prove the test can fail.

### 3. Synthetic and test data

- A Party carries a kernel-owned `synthetic` flag, set only by an audited command (guard GM9).
- The compiler drops a population row when it, any row it references, or (inside `exists`) a related row names a
  synthetic party. Filters cannot read the flag (`metric.reads_synthetic_flag`), so no definition re-includes them by
  accident; `include_synthetic` needs a reason (QA metrics).
- Every analytics view is per tenant (no cross-tenant rollup exists). Test tenants (`tenants.environment = 'test'`)
  get BI mappings only in test environments. A cross-tenant platform rollup, when one is built, must drop test
  tenants with its own test (not in the spike). Golden test tenants run every metric in CI (GR4).
- Billing, CRM sync and messaging use the same exclusion predicate (follow-up, not in the spike).

### 4. Where analytics runs

| Option | Monthly cost | Verdict |
|---|---|---|
| **A. `analytics` schema in the operational Postgres, read on a hot-standby streaming replica** | Free software. Self-hosted replica: one more container or VM. With no replica (small deployments): the primary with a separate pool, statement timeout and the least-privilege role | **Now.** Same dialect as the app, so one compiler and an exact parity test; freshness in seconds; grants and RLS as on the primary; the replica keeps BI and exports (GR6) off the primary |
| B. Per-tenant Parquet + DuckDB (ADR 013) | Free (DuckDB, Parquet); object storage at cents per GB | **Next**, for exploration and plain-language questions: exported per tenant from the same fact views; the compiler gets a DuckDB target and the same parity test |
| C. Managed Postgres read replica (for example a cloud provider's flexible server replica) | Paid, roughly the primary's price again: about $13–15/month on a burstable 1-vCPU tier, about $125–150/month on a 2-vCPU general-purpose tier, plus storage (list prices, to confirm) | **Proposal only**, when the deployment is managed |
| D. Managed warehouse (BigQuery, Snowflake and similar) | Paid: BigQuery on-demand about $6.25 per TiB scanned after 1 TiB free per month, storage about $0.02/GB; Snowflake from about $2–3 per credit, an extra-small warehouse uses 1 credit per hour running (list prices, to confirm) | **Proposal only**, if cross-tenant volume or BI concurrency outgrow A and B |

Nothing paid is created by this decision.

### 5. Tenant scoping in BI tools

- BI tools (free ones such as Metabase, Superset or Grafana, self-hosted) connect with a **login role per tenant**,
  or per tenant and org-unit set. The role has `USAGE` on the `analytics` schema and `SELECT` on its views only: no
  tenant table, no private schema, no mapping table.
- `analytics.bi_access` maps each role to one tenant and optional org units. Every BI view is a `security_barrier`
  view that keeps only fact rows of the mapped tenant (`session_user`), and of the closure of its org units when it
  has some. An unmapped role matches nothing (fail closed).
- **Two walls.** The views are owned by `analytics_owner`: no login, `SELECT` only on tenant tables, **no
  BYPASSRLS**. Every kernel-protected table in every placement schema gets two row policies for that owner
  (`analytics_protect`): `bi_read` (permissive) admits the tenant the BI session is mapped to, `bi_wall`
  (restrictive) requires it. So the view's tenant filter is the first wall and row security the second; a BI
  session that forges the kernel's tenant settings (the kernel policy is permissive for every role) still reads
  only its mapped tenant. The scope check passes with either wall removed and fails with both removed.
- `security_invoker` views were not used: they need `SELECT` on the tenant tables for every BI role, which puts
  the tables one forgotten policy away from a BI tool. The org-unit scope is one wall (the view); finer scopes stay
  in the app.
- The org-unit scope column is not declared freely: it is the hierarchy attribute (closure column) of the metric's
  policy entity, the same one the Cedar policy reads. Finer scopes (a tutor's own sessions) stay in the app's tiles.
- GUC-based RLS was rejected: BI tools cannot be trusted to set session settings per query.
- **Residual risk: planner statistics.** A BI role can `EXPLAIN` a view; row estimates come from table statistics
  over all tenants of the schema, so they hint at other tenants' volumes (estimates, never rows or exact counts).
  Mitigations: tenants for whom that matters get their own schema or database (their statistics are their own);
  BI roles get no access to `pg_stats` (default); a managed BI tool can block raw `EXPLAIN`. Accepted for shared
  tenants.

### 6. Amendment (22 Dec 2026): the app's measures come first, on the list path

The app needs its tiles and reports before any analytics target exists. Its measures are computed inside the generic
list query instead of by a second compiler, so section 1 changes as follows for them:

| Section 1 says | Now | Why |
|---|---|---|
| One file per version, `metrics/<id>.v<n>.yaml`, with `version`, `owner` and a fingerprint lock | One `packs/<pack>/metrics.yaml` per pack, which is the owner; no version and no lock | Nothing outside the app reads a figure yet. A figure whose meaning changes takes a new id. **Review alone holds this rule** until the analytics views, which need the versions and the lock, are built |
| A CEL filter over fields, refs and relations | `filter` and `part` are typed list filters (docs/filters.md) over the entity's `list.filter` | One compiler, contract and set of limits for lists and figures; an unknown field or value is refused, never guessed |
| `access` names the roles that may see a metric | No roles. The reader's own list access decides: the same view rule, module switch and field masks | A figure adds nothing to what its reader can list and count already. A role list beside the view rule could only disagree with it. Who may see none of the records gets no figure |
| Measures, time basis and dimensions are non-null | Nullable fields are allowed; a null, or a value masked from the reader, adds nothing to a sum, an average, a median or a distinct count | No arithmetic is written in a definition, so there is no expression whose null could be read two ways. An average over optional ratings is the average of the ratings given |
| `count`, `distinct`, `sum`, `ratio` | Also `average` and `median`; `share` is the ratio of two counts and `ratio` that of two sums of whole numbers (`of` over `over`), both parts kept; an average or a median says in `whole` how many records it is taken over, those with a value its reader may see, also per group; `once_per` counts a series once | Asked for by the reports. None of them can be rolled up, like distinct counts: each is computed from the records |
| `sum {expr, unit}` | A field, a span, a count, a ratio or an age the blueprint offers in `list.measure` | What may be measured is the entity's own declaration |

Not built yet: versions and the lock, day, week and month grains, the synthetic flag, and the analytics views. Sections
2 to 5 stand for them, and they read this catalogue when they come.

How the kernel computes one (`Browse.measure`): its records are the reader's list, and every column is read through the
reader's masks; there is no other path to a figure. `GET /v1/metrics/{entity}` lists the measures (`GET /v1/metrics` those
of every entity the reader may see, each with its `entity` and whether its goal is the agency's, `goal_own`) and
`GET /v1/metrics/{entity}/{id}` answers one, narrowed by the list's own parameters and cut by its declared fields. A
field hidden from the reader has one empty category, never its values. Start-up refuses a pack whose measure does not fit
its table.

An agency adds its own in the setting `metrics.own` (type `metric_set`, tenant scope, at most 50): the same entries, with
`labels` (a text per language, English at least) for `label`. Each is checked against its entity before it is stored: a
pack measure's id, an entity the lists do not serve and a field its list does not offer are refused (`metric.invalid`, or
the filter's own refusal). It is checked again when read, so one that a pack update broke is left out of the catalogue
and never computed. The entity's metadata lists what may be measured (`list.measure`).

A count, a ratio of counts or an age is measured as the list shows it, each related row under the reader's own view, and
worked out once per record. The number on a hidden row is not in it, so two readers may get two averages, as their lists
show two numbers. A ratio of counts is a percentage: it has an average and a median, and its sum is refused.

A share whose `part` asks about related records, or counts them, is empty, never 0, for a reader who may
see none of those records, or once their module is off: what they may not know is not told as "none".

A ratio divides the sums, never averages the records' own ratios: a tutor with ten places weighs ten times one with a
single place. A record where either number is missing, or masked from the reader, adds to neither sum.

A measure may carry a `goal`: the `value` to reach, from where a figure short of it is a warning (`warn`), and whether
`more` or `less` is better. The pack may give one for every agency; an agency sets its own for a pack's measure in
`metrics.goals` (type `metric_goals`), and in the measure itself for one of `metrics.own`. A goal is served with the
measure's definition, to whoever may read the measure; it changes no figure.

A joint session is one parent occurrence with a child per tutor. A figure of delivered work leaves the parent out; a
figure of meetings leaves the children out. The pack says which one each figure takes.

## Alternatives considered

- **SQL views written by hand per dashboard:** the failure this record exists to prevent.
- **Analytics only in DuckDB now (ADR 013 as written):** a second SQL dialect before parity is proven, and an
  export pipeline to run before the first dashboard. Kept as stage B.
- **A metrics product (dbt semantic layer, Cube):** another definition language beside CEL and blueprints; its
  open-source parts are free, but the app would still need its own copy of each rule. Not now.
- **Pre-aggregated daily tables rolled up by BI:** wrong for distinct counts and ratios.

## Consequences

- Adding a KPI is a YAML file and a regenerated view file; a changed KPI is a new version.
- A rule a report needs and the catalogue cannot express is a compiler or blueprint change (AGENTS rule 1), never
  SQL in a dashboard.
- BI shows tenant-wide and org-unit scopes only.

## How it is enforced or revisited

Spike S8 (`spikes/s8-metrics/`): load-time validation with reason codes, the fingerprint lock, a staleness test on
the generated views, the kernel SQL lint on every app query, the parity test (app = BI = oracle), the scope test
(coordinator of a sub-unit and of one site, unmapped BI role, no reach into tenant tables, the mapping or the
private schema, forged tenant settings), a placement test (a tenant in its own schema: app = BI; a later tenant is
a placement gap), the residual differential against the kernel's list path, a hostile-string test over every
definition field, and mutation checks (view keeps synthetic parties, inside `exists` too, buckets in UTC, keeps
excluded states, drops the org-unit scope; each tenant wall alone holds, both removed is caught; app drops the
residual; three-valued `!=`). Revisit when stage B (DuckDB) starts: it must pass the same parity test.
