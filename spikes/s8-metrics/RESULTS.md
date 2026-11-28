# S8 results (26 Nov 2026)

**Verdict: passed.** One definition per KPI compiles to the app's tile query and to the analytics views; both equal an
independent oracle on every cut; scoping holds on both sides; every check fails when its protection is removed.
ADR 025 accepted; ADR 013 amended (analytics runs first on a Postgres read replica, DuckDB follows).

Run: shared runner, Postgres 17 in a throwaway container (2 CPUs, 1 GB), debug build, `./run.sh test`.

## Data

Three tenants (zones Europe/Paris, America/New_York, Pacific/Auckland, set through the `tenant.time_zone` config
overlay), each with an org tree (root, a sub-unit, three sites, one site under the sub-unit), 6 tutors (1 synthetic),
24 learners (3 synthetic, 2 inactive), 26 series (one ended, one with only the synthetic tutor, learners with two
series), about 300 sessions per tenant over January to April with every outcome (held, learner absent, tutor absent,
missed, cancelled, archived, planned), substitutes, missing and unsigned reports, and two time-zone edges per tenant:
23:30 local on 31 January for one hour (across local midnight and the month end) and 00:15 local on Monday
2 February (another day and week in UTC for two of the three zones). 3,458 rows in all. Since the review round the
third tenant (Auckland) is **placed in its own schema** (ADR 003): its tables, including the spike-local `parties`,
live in `t_south`, and the control-plane row says so. Fixtures only (AGENTS "Test sizes"); no scale claim is made.

## The six KPIs

| Metric | Population (CEL) | Measure | Grains |
|---|---|---|---|
| `active_learners` | occurrence, `status == 'done'` | distinct `beneficiary_id` | day, week, month |
| `sessions_held` | occurrence, excluding `cancelled` | ratio: `status in ['done', 'beneficiary_absent']` | day, week, month |
| `attendance_rate` | participation, `role == 'beneficiary' && occurrence.status in [...]` | ratio: `joined_at != null` | day, week, month |
| `hours_per_tutor` | participation, provider role, joined, held session | sum of `occurrence.ends_at - occurrence.starts_at` (s), per `party_id` | week, month |
| `unassigned_learners` | party, active learner, `!series_as_beneficiary.exists(s, s.status == 'active')` | count | total (snapshot) |
| `report_completion` | occurrence, held | ratio: `reports.exists(r, r.status == 'signed')` | day, week, month |

All are cut by `site_id`, scoped by the coordinator policy (`resource.site in principal.scope`), and drop synthetic
parties. Sample (tenant on New York time, by month): 154 held of 242 planned; 133 of 154 learner participations
present; 89 of 154 held sessions with a signed report; 182 hours over 5 tutors, a substitute's hours counted for the
substitute; 4 unassigned learners (two with no series, one with an ended series, one whose only series has the
synthetic tutor).

## Checks

| Test | What it proves | Result |
|---|---|---|
| `parity_every_tenant_metric_grain` | app query = BI view = oracle for 3 tenants × 6 metrics × every grain, plus each metric cut by `site_id` at its coarsest grain (63 cuts, 126 comparisons); none empty; UTC bucketing gives other numbers for every tenant (the edges matter) | 0 mismatches |
| `scope_coordinator_counts_only_their_sites` | coordinator of the sub-unit (one site through the closure) and of one site: app (Cedar residual) = BI role mapped to the same org units = oracle (252 comparisons); scoped numbers differ from tenant-wide ones for every metric; a tutor is refused (`metric.not_visible`); an unmapped BI role sees no row; BI roles cannot read tenant tables or the private schema; a mapped role sees exactly its tenant | passed |
| `nullable_comparisons_follow_cel` | `substitute_id != provider_id` gives the interpreter's answer (true when there is no substitute) | passed |
| `bad_definitions_are_refused` | 14 broken definitions refused with their codes: changed without a version, removed version, label instead of a state id, free-text filter, grain without time basis, non-timestamp time basis, synthetic opt-in without reason, filter reading the synthetic flag, unknown state in exclusions, unsupported CEL, `null` on a required field, ordering on a nullable field, unknown policy entity, non-dimension field | passed |
| `app_sql_passes_the_kernel_lint` | every app query passes the kernel's SQL lint (bound `tenant_id = $1` in each SELECT block naming a tenant table, sub-selects included); removing the base predicate fails it | passed |
| `catalogue_loads_locked_and_generated_file_is_fresh` | the lock matches the definitions; `generated/analytics.sql` is what the compiler emits (also `emit --check` in `run.sh`) | passed |
| `hostile_strings_never_change_the_emitted_sql` | 6 hostile values (newline + statement, quote break, comment break, `--`, double quote, dollar quote), alone and appended, in every string field of every definition: 1,140 loads, each refused or emitting the clean token shape (72 accepted, all unchanged) | passed |
| `pack_changes_need_a_new_version` | a new occurrence lifecycle state in the pack changes the fingerprints: `metric.changed_without_version` | passed |
| `unrelated_columns_change_no_fingerprint` | a new column on each table a metric reads (blueprints and the spike-local parties), a retyped column no metric reads, and an access attribute only tutors' policies read leave every fingerprint as it is | passed |
| `read_inputs_change_the_fingerprint` | a retyped read column, a new participation role and the coordinators' view reading a new attribute leave attendance_rate's SQL byte-identical and still refuse (`metric.changed_without_version`); so does an edited filter | passed |
| `read_set_covers_every_column_the_sql_names` | every `alias.column` in both targets (app query with a coordinator's residual) is in the metric's read set | passed |
| `access_rules_are_fingerprinted_whatever_the_caller` | a parent metric's fingerprint changes when its children-based rule reads another attribute; a metric whose roles see nothing is refused (`metric.roles_see_nothing`) | passed |
| `flipped_access_conditions_change_the_fingerprint` | negating the coordinators' occurrence condition changes every metric it scopes | passed |
| `canonical_residuals_ignore_order_only` | the canonical residual ignores the order of parts and placeholder numbering, and tells other conditions apart | passed |
| `old_scheme_locks_are_refused_and_relocked_deliberately` | a scheme-1 lock is refused at load; the relock accepts it unchanged, refuses a definition change, a dropped version and a same-scheme lock | passed |
| `policy_entity_on_another_table_needs_an_attribute_map` | `unassigned_learners` (population `parties`, policy entity Occurrence) without `access.attrs`: `metric.policy_entity_mismatch` | passed |
| `nullable_measures_are_refused` | `ends_at - joined_at`: `metric.arithmetic_on_nullable`; distinct on `substitute_id`: `metric.nullable_measure` | passed |
| `party_fields_cover_every_party_reference` | `party_fields` covers every blueprint attribute typed `User`; dropping `substitute_id` is reported | passed |
| `synthetic_through_unread_refs` | learner participations (filter does not read `occurrence`): app = oracle, rows of sessions with a synthetic tutor dropped | passed |
| `bi_follows_placement` | for the tenant in its own schema, app = BI for every metric; BI cannot read `bi_access`; no placement gap; a tenant added later in a new schema is a gap until reinstall | passed |
| `bi_tenant_wall_holds_without_the_view_filter` | view tenant filter removed: row security still keeps a BI role to its tenant, also with forged `app.tenant_id` / `app.tenant_at` | passed |
| `residual_translator_matches_the_kernel_list_path` | for each tenant and four coordinator scopes (root, sub-unit, one site, none), the occurrence and participation ids the compiler's residual admits = the kernel's own `Records::list` (paginated): 4,690 rows | passed |

### Mutation checks (`mutations_are_caught`)

| Fault (one side only) | Caught by | Result |
|---|---|---|
| View keeps synthetic parties | parity, BI side | 63 mismatches, all 6 metrics |
| View buckets in UTC | parity, BI side | 29 mismatches, the 5 time-based metrics |
| View keeps an excluded state (`cancelled`) | parity, BI side | 12 mismatches, `sessions_held` |
| View keeps synthetic parties inside `exists` only | parity, BI side | 6 mismatches, `unassigned_learners` |
| BI views drop the org-unit scope | scope run (one-site BI role), BI side | 63 mismatches, all 6 metrics |
| BI views drop the tenant mapping | scope check (`bi_walls`) | not a breach: row security holds |
| Owner's row policies allow all (single wall) | scope check | not a breach: the view filter holds |
| Both tenant walls removed | scope check | caught (an unmapped role sees rows) |
| App drops the Cedar residual | scope test, app side | 63 mismatches (sub-unit coordinator gets tenant-wide numbers) |
| `!=` rendered three-valued | nullable test | differs for every tenant |

Each fault shows only on its own side (the other side stays equal to the oracle), and the clean views pass again
after the faults.

## Timings (debug build)

| Step | Time |
|---|---|
| Cold build of the spike (kernel, Cedar, CEL, driver) | 104 s |
| Load and validate the catalogue (6 metrics, against the pack; since the review the fingerprint compiles both targets) | 10 ms |
| Same, scheme 2 (Cedar engine built at load, 4 access probes per metric), debug build, `catalogue_loads_…` | 270 ms (scheme 1 on the same machine: 183 ms) |
| Emit all targets (views file and 6 app queries) | 0.25 ms |
| Database setup (create, kernel migrations, seed, row policies, views) | 0.6 s |
| App path, 63 cuts (role check, Cedar residual, zone through the kernel's config resolver, tenant transaction, query) | 694 ms in all, about 11 ms per cut |
| BI path, 63 cuts (two placement branches, row policies) | 475 ms in all, about 8 ms per cut |
| Oracle, 63 cuts | 1.7 s (interpreted CEL row by row) |
| Whole test suite (16 tests, 9 throwaway databases) | 35 s |

At this size the timings only show that nothing is pathological; query cost at scale belongs to the S1-sized data
set (proposed follow-up: run the six metrics on the S1 seed and read the plans).

## Findings (in `docs/lessons.md` M1 to M6)

- **SQL NULL is not CEL null (M1).** `coalesce(a <> b, false)` is still wrong for CEL's `!=`. Fixed generically:
  `IS [NOT] DISTINCT FROM` when a side is nullable, plain operators otherwise (indexes still apply), ordering on
  nullable fields refused.
- **Distinct and ratio are not additive (M2).** The views keep fact rows; each grain and cut is aggregated from facts.
- **Archive hides outcomes (M3).** `archived` is reachable from every outcome, so archived held sessions drop out of
  "held". Not fixed in the spike: the blueprint should keep archive apart from the outcome (GT9).
- **BI scope comes from the policy entity (M4).** The scope column is the policy entity's closure attribute, not a
  free declaration.
- **Versions (M5)** and **synthetic rows through refs and relations (M6).**

## Review round (26 Nov 2026)

An independent review of the first version found 12 problems. Each fix is generic and has a check; the new checks
were run on the code before the fixes (same seed, with the moved tenant) and failed there:

| # | Finding | Fix | Check, result before the fix |
|---|---|---|---|
| 1 | `label` reached an SQL comment raw (DDL injection as the analytics owner) | Strict grammars for every name that reaches SQL, the description only quoted, no label in SQL; a CEL parser panic is a refusal; label in the fingerprint | `hostile_strings_…`: **failed** (`label = "metric.active_learners\nDROP TABLE parties; --"` changed the SQL) |
| 2 | BI ignored tenant placement | One `UNION ALL` branch per placement schema, recorded placements and a gap check; own database = own install (ADR 025 §2) | `bi_follows_placement`: **failed** (BI differs from app for the moved tenant) |
| 3 | One BI wall, owner with BYPASSRLS | Owner without BYPASSRLS; permissive + restrictive row policies keyed on the BI mapping on every protected table; `security_invoker` rejected with reasons (ADR §5) | `bi_tenant_wall_…`: **failed** (BI role saw 2 tenants without the view filter) |
| 4 | Fingerprint covered the text only | Covers compiled SQL, entity metadata and closed lists, access map, synthetic declaration, default zone, compiler version | `pack_changes_need_a_new_version`: **failed** (no refusal) |
| 5 | Oracle shared `party_fields` | Oracle derives party columns from the blueprints' access attributes; coverage check | `party_fields_cover_…`: passed before (the list was complete; it guards future drift) |
| 6 | Two residual translators | Fixed later (branch `feat/residual-renderer`): the kernel exposes its renderer (`Residual::to_sql`, `SqlTarget`, `SqlParam`); the compiler's copy is deleted and the differential check now holds the kernel renderer, through the attribute map, to the list path | `residual_translator_…`: passes (4,690 rows equal) |
| 7 | Residual mapped by column-name coincidence | Same table, or explicit `access.attrs`; unmapped attribute fails closed | `policy_entity_…`: **failed** (no refusal) |
| 8 | Claims without tests | Platform-rollup claim removed (no cross-tenant view exists); zone read through the kernel's `Settings`; BI cannot read `bi_access` tested | `bi_follows_placement` asserts the mapping is unreadable (it already was) |
| 9 | Missing mutations | `ViewNoScopeFilter`, `ViewExistsKeepsSynthetic`; the tenant walls checked by the reusable scope check (`bi_walls`), each alone and both removed | caught (table above) |
| 10 | Synthetic semantics differed | Every declared ref joined and excluded, read or not | `synthetic_through_unread_refs`: **failed** (app 282, oracle 270) |
| 11 | Nullable fields in `-` and measures | Refused at load; dimensions and refs non-null too | `nullable_measures_are_refused`: **failed** (no refusal) |
| 12 | `EXPLAIN` row estimates | Documented risk and mitigations (ADR §5) | none (documentation) |

The fingerprint scheme changed, so every lock entry was rewritten once with `emit --relock` (a scheme change, not a
definition change; the six definitions are unchanged apart from the attribute map on `unassigned_learners`).
Findings: `docs/lessons.d/s8-metrics.md`.

### Fingerprint scope (scheme 2, branch `fix/s8-fingerprint-scope`)

Scheme 1 hashed the whole metadata of every entity a metric touched, so a new column on sessions, participations or
reports changed all six fingerprints with byte-identical SQL, and every pack change on those tables was refused.
Scheme 2 (`src/fingerprint.rs`) hashes the definition, the compiled SQL and only the inputs the metric reads,
including its roles' view rule (a canonical residual, probed with and without scope units and children), not the
access attributes or policies only other roles get (the planning pack adds one only remote coordinators read; on top
of this branch it passes `emit --check` unchanged). The lock
was rewritten once with `emit --relock`, which first checked all six entries against scheme 1 (all matched); the six
definitions and the generated SQL are unchanged apart from the fingerprint comments. No version was retired. Findings:
`docs/lessons.d/fix-s8-fingerprint-scope.md`.

## Decisions confirmed (ADR 025)

1. Definition format: population (entity + CEL filter), measure, per key, time basis and zone rule, grains,
   dimensions, exclusions, access (roles + policy entity), owner, version with a fingerprint lock.
2. One compiler, two Postgres targets, parity against an independent CEL oracle.
3. Analytics on the Postgres read replica first (free); DuckDB per tenant next (free); managed replica or warehouse
   only as priced proposals.
4. Synthetic parties excluded by the compiler everywhere; test tenants only in test BI mappings (no cross-tenant
   rollup exists).
5. BI tenant scoping by per-tenant login roles, a fail-closed mapping and security-barrier views owned by a no-login,
   read-only owner without BYPASSRLS, plus row policies on the tables (two walls); one view branch per placement
   schema.

## Not done (follow-ups)

- The app path is the spike's own runner of the kernel's tenant transaction (same `tenant_ctx`, same app role, the
  kernel lint and access engine): the kernel needs an aggregate read on `Records` to serve tiles for real.
- No Party module: `parties` is spike-local; the `synthetic` flag is seeded, not set by an audited command.
- Seeding writes outcomes directly instead of through timer runs (the metrics read only materialised state).
- Tenant-defined metrics, metric retirement, DST-boundary cases, `record` zone rule, export jobs (GR6), tile total =
  list total (GR5), the DuckDB target and a CI job on golden tenants (GR4).
