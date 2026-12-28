# 029. Platform operator and the config console

- **Status:** proposed (paper; the code lands in the BO-P and BO-K branches that follow it)
- **Date:** 2026-12-21

## Context

The platform needs a console for two audiences: the **platform operator** (whoever runs the platform: tenants, packs
and versions, platform defaults and kill switches, audit, support access) and the **tenant admin** (the agency's own
settings, theme, modules and automations, roles, messages, and publishing a change). Today a tenant admin can only
read and change settings one key at a time (`GET`/`PATCH /v1/settings`, ADR 024), platform values come from the
deployment's configuration file (`ConfigSource::platform`), there is no operator principal at all, and the trail of a
config change lives in each tenant's own trail.

The risk of an operator console is the usual one: a "super user" that reads every tenant's records through a bypass
of row-level security, and config changes nobody can explain afterwards. ADR 003 (one kernel door, fail-closed tenant
context) and ADR 004 (Cedar decides) must hold for the operator too.

## Decision

1. **Operator identity.** Operators are accounts of their own identity project (ADR 006: Zitadel, API only), never a
   member of any tenant and never a Party in one. Tokens are told apart by **audience**: the operator project has
   its own application, so an operator token carries the operator audience (`AP_OIDC_OPERATOR_AUDIENCE`,
   infrastructure in `config/env.yaml`) and never the tenant one (`AP_OIDC_AUDIENCE`). The tenant verifier
   (`crates/server/src/oidc.rs`) already requires the tenant audience, so tenant routes refuse an operator token as
   `auth.invalid_token`; the operator verifier requires the operator audience and refuses every tenant token, and the
   two audiences must differ (a startup check refuses equal values). Operator routes live under `/v1/platform/*`,
   declared in `routes.yaml` like every route, with their own Cedar policy set (operator roles are platform data,
   not tenant roles). A person who is both an operator and a tenant member holds two separate sessions.
   - **As built (22 Dec 2026), who becomes an operator.** One platform admin asks and a second one confirms: always for
     an invitation, and for the removal of a platform admin; any other removal takes effect at once, since it only takes
     away. An invited person joins with an operator token and the provider-verified address that was invited, once,
     within `operators.request_hours`. At least two platform admins remain. An admin cannot end a request to remove them. The app role may write the table now, held by
     a trigger that asks for the same confirmed request, so code that forgets a rule cannot add an operator. It is no
     defence against someone who runs their own SQL as the app role: they could write both names of a request. Nothing
     is emailed yet: the admin hands over the link.
2. **Config and metadata, never records.** An operator reads and changes tenant metadata (name, status, placement,
   pack and version, domains) and tenant config (values, overlay, versions). An operator never reads tenant records.
   **There is no RLS bypass**: no role with `BYPASSRLS`, no `SET row_security = off`, no query outside the tenant-bound
   builder. Platform tables (operators, tenants' metadata, platform values) are not tenant tables. They are reached
   through the kernel's **platform transaction**, a second mode of the one kernel door (ADR 003, revised): the same
   kernel code opens it, no module opens a connection, and it sets **no tenant**, so `current_tenant()` is NULL and
   every forced-RLS tenant table answers no rows inside it (fail closed). Platform tables are never joined to tenant
   records. The audit table and support grants hold a `tenant_id` and are read per tenant (items 3 and 4).
   - **Suspending a tenant (22 Dec 2026).** A platform admin suspends or reopens a tenant with a reason. The live
     `tenants` row decides inside every tenant transaction (`tenant_ctx`, ADR 003): nobody signs in, reads, writes or
     is sent anything from the next transaction on, whatever a server has cached, and all data is kept. Known limit: a
     message a worker had already claimed when the tenant was suspended may still go out. The answer is
     an unknown tenant's, so suspension is not told to a stranger. Only the platform module opens a suspended tenant:
     to read its audit log and to reopen it. The app role may set `tenants.suspended_at` and no other column.
   - **Adding a tenant (22 Dec 2026).** A platform admin gives a name, an environment, the first administrator's email,
     a reason and optional tenant settings. One transaction writes the tenant (always in the shared tables; moving it
     stays the database owner's), its root org unit, the membership of its first administrator, the settings, the
     operator's audit row and the invitation. The operator becomes no member. The invitation is created in the new
     administrator's name, so the ordinary redeem rules hold unchanged: only a sign-in whose verified address is the
     invited one becomes that administrator, once, before it expires. Nothing is emailed yet: the operator hands over
     the link. An expired one cannot be renewed from the console yet.
     `GET /v1/platform/tenant-settings` (28 Dec 2026) lists the settings that can be given, with their type, bounds and
     choices, before the tenant exists, to whoever may add one. It leaves out what the write refuses: a secret, and a
     list the tenant's own administrator confirms (ADR 041). Adding the tenant checks what it is given against the
     platform's values of that moment, and refuses linked settings that do not agree (a default language outside the
     languages offered), as the tenant's own save does.
3. **Support grants.** Records are reachable only through a support grant: asked by an operator with a reason,
   time-boxed, **read-only**, and stored as a row in the tenant that the tenant's admins see (and can revoke). The
   bounds are declared platform keys with `min` and `max` (ADR 024): `support.grant_max_minutes` (default and max
   480) and `support.single_approval_max_minutes` (default and max 30); a grant longer than the second needs a
   **second operator who is not the requester** (an operator approving their own grant is refused). Under a grant
   the operator acts as a principal of that tenant through the normal tenant door: tenant context, RLS and Cedar
   apply. The grant names only the pack's **declared support role**: a role the pack lists as its support role,
   checked at load to hold no write, command or admin action and no `view_internal` (internal fields stay masked;
   ADR 004). A grant naming any other role is refused. An expired or revoked grant fails closed at the next request.
   - **As built (22 Dec 2026).** `support_grants` is a tenant table under forced RLS. A grant up to
     `support.single_approval_max_minutes` starts when asked; a longer one waits, lapses unanswered after
     `support.grant_max_minutes`, and starts when a second operator approves. The database also refuses a requester's own
     approval, a start without the needed approval and a longer window than asked. The role is the config key
     `support.role`, pack level only. It is checked when the kernel starts. A support session answers no to every
     action but reading, and reads a row only when the pack's policies and the tenant's own both allow it: a policy set
     the tenant publishes can narrow what support sees and never widen it. Records
     are read at `/v1/platform/tenants/{id}/support/{grant}/records/...`: operator tokens stay refused on tenant routes.
     The audit row (the path, never the filters) is committed before the read. The tenant's admins list and end grants at
     `/v1/support-grants`; nobody is notified yet. They see the work address of the
     operator who asked and of the one who approved, so they know who reads.
     The apps' client diagnostics (k-client-diagnostics, scrubbed crash reports and failed calls) are read the same way,
     at `/v1/platform/tenants/{id}/support/{grant}/diagnostics` through the same door, its audit row first: the owner
     decided on 26 Dec that operators have no standing read of them, not even one named tenant at a time.
     Accepted limit: nothing counts one operator's short grants on a tenant, so a second one can follow the first without
     a second operator. Each has its reason and its rows in the log, and the tenant's admins see and end it.
4. **One audit table.** Every operator action and every tenant-admin config change lands in one append-only audit
   table: who (operator or tenant principal), which tenant (`tenant_id`, NULL for a platform-only change), what (key
   or object, from and to), when, and a reason (required, non-empty; typed, or generated for a low- and medium-risk
   tenant publish: amendment of 23 Dec below). Reads under a support grant are audited too: one row per request,
   with the grant id and the route. No update or delete path exists for it, in code or in
   grants. The tenant's own trail keeps its entries; the audit table is what the operator and the tenant admin read
   for config history.
   - **Reason (revised 22 Dec 2026).** Never empty. A person types it for every operator action and for publishing
     screens. A tenant's `PATCH /v1/settings` may leave it out: the server then writes one that names the changed keys,
     marked in its own field (`reason_generated`). **Temporary gap:** a change of a `high` risk key is meant to need a
     typed reason too, and is not refused without one yet; that refusal lands with the publish-reason rule, once the
     settings page sends the reason.
     The same holds for a provider connection and its secrets (ADR 034 and 037): each change has its row, for a secret
     with the marker only, and takes an optional `reason`.
   - **Scope.** The table has forced RLS on `tenant_id` like every tenant table. A tenant admin reads it only
     through the tenant door, so they see their own tenant's rows and never another tenant's nor the platform's own
     (a NULL `tenant_id` matches no tenant). Operators read it through the platform door's own reader, which names
     the tenant explicitly.
   - **Secrets.** A change of a `secret` key writes neither its old nor its new value: from and to hold a marker
     (`{"secret": true}`), never the value or a fingerprint of it (a short secret's hash can be guessed).
5. **Platform values in the database.** Platform values move from the deployment file to a versioned platform table.
   Each value is checked against its key's declared type, `min` and `max` (ADR 024) at write. A platform value stays
   the ceiling of pack and tenant values for a `ceiling` key (C47, ADR 026: a tenant lowers it, never raises it).
   The deployment file only seeds the first version; after that it holds infrastructure and secrets only.
   Kill switches are declared keys of platform scope like any other.
   - **As built (22 Dec 2026).** `platform_values` holds one document per version, append-only; the newest holds. A
     change names the version it was computed from, needs a reason and a platform admin, and writes one audit row per
     key. The first version starts from the host's own values. Servers keep a copy: background work reads it again
     every round, so a paused flow stops at the next round on every server; a request uses a copy no older than the
     placement cache's time (30 s). Keys read once at start-up (the kernel's list and filter limits, the identity
     client's) are shown but refused (`platform.value_read_at_start`) until they are read live.
     A secret key's platform value stays with the host too (ADR 034; `platform.value_secret`). No version holds either
     kind, not even the first one: their value is the host's, whatever the version. A key that becomes one of them later
     leaves the next version; older versions keep what they held. For the other keys, a host value changed after the
     first version has no effect.
     The list says what a value may be made of (`options`): the declared choices, or the ids of the pack's
     modules, or of its automations a setting may name (none that always runs); empty when any entry of its type may be tried.
   - **Provider connections (24 Dec 2026, ADR 037 decision 3).** `GET /v1/platform/connections` lists every tenant with
     each connection's kind, provider, state, last coded failure and time of change, for the three operator roles. No
     setting, secret, author, message or recipient. A tenant whose database does not answer is listed as not reachable,
     after 2 s; a database silent twice in a row is not asked again for its other tenants.
   - **Overview (25 Dec 2026).** `GET /v1/platform/overview` answers counts only: tenants active and suspended, support
     grants live and waiting, operator requests waiting for a second admin. Each number needs the view action of its own
     area, all of them or no answer. It names no tenant and no person. A tenant whose database does not answer still
     counts as a tenant, and `unreachable` says how many the support numbers leave out.
6. **Tenant config versions.** Each tenant has at most one draft of its config overlay. Publishing a draft writes one
   new version in one transaction, with a reason (typed, or generated when every change is low or medium risk:
   amendment of 23 Dec below), after the publish checks (range, ceiling, theme contrast, template
   variables) and the existing optimistic version check of the tenant overlay: a stale draft is refused, never
   merged. History lists versions; restore is the publish of an old version as a new one (history is never
   rewritten). A pack upgrade is shown first as a dry-run diff of the new pack against the tenant's overlay:
   `GET /v1/platform/packs/{id}/dry-run?tenant=<uuid>` (row bo-packs-versions, `packs/README.md`), on the candidates
   of `AP_PACKS_CANDIDATE_PATH`. A pack's version is its id, origin and content digest; it reads one tenant's config
   and writes nothing, no audit row either.
7. **Registry presentation beside the registry.** How a key is shown (group, help text key, risk `low`/`medium`/
   `high`, order) is pack data in `packs/core/config-registry.ui.yaml` with help strings in its own i18n files, read by
   the manifest loader and checked against the registry (every key has one entry, every entry names a key). The
   kernel carries it through and decides on it in one place only: whether a tenant publish needs a typed reason
   (amendment of 23 Dec below). `GET /v1/settings/explain` answers, for the same principals as
   `GET /v1/settings`, each key's value at each level (platform, pack, targeted, tenant), ceiling, range or allowed
   values and org-unit override count; a secret key never carries a value.

## Alternatives considered

- **Operator as a tenant role with RLS bypass:** one query reads every tenant's records; a bug in a console page
  becomes a cross-tenant leak. Refused (ADR 003).
- **Operator as a member of each tenant:** every tenant's member list would show it, and removing it from one tenant
  would be a per-tenant chore; support access would be permanent instead of time-boxed.
- **Config history from the tenant trail only:** the platform's own changes (platform values, tenant status) have no
  tenant; one audit table answers both questions.
- **Presentation in the kernel's registry types:** mixes what a key is with how one console shows it; every UI wording
  change would be a kernel change.

## Consequences

- Operator routes and the platform tables are tier 1 (identity, tenancy, access): BO-P builds them after this ADR is
  approved, each with its mutation checks.
- ADR 003 gains the platform transaction as a second mode of its one door, and ADR 006 the operator project and its
  audience (dated revisions in both, this branch).
- Platform values need a migration and a seed from the deployment file; the edge's `platform_setting` reads the
  current version.
- The tenant admin's settings page publishes drafts instead of patching keys one by one; `PATCH /v1/settings` stays
  for single changes and also writes to the audit table.

## How it is enforced or revisited

- A fitness check refuses `BYPASSRLS`, `row_security` and any raw tenant-table query outside the tenant-bound builder
  (existing RLS lint, extended to the platform crates).
- Tests: an operator token on a tenant route and a tenant token on `/v1/platform/*` are refused, and equal operator
  and tenant audiences fail at startup; an operator reads no tenant record without a grant, and a tenant table read
  inside the platform transaction answers no rows; a grant expires and is refused after its end; a grant over
  `support.single_approval_max_minutes` without a second operator is refused, and so is an operator approving
  their own grant; a grant naming a role other than the declared support role is refused, and a support role with a
  write action or `view_internal` fails at load; a read under a grant writes an audit row with the grant id; a
  tenant admin reads no other tenant's audit rows nor the platform's own; a secret key's change writes an audit row
  that holds no value; the audit table refuses update and delete; a platform value above a key's `max` is refused;
  a tenant value above a `ceiling` key's platform value is refused; publish of a stale draft is refused; restore
  writes a new version; explain never returns a secret key's value. Each refusal has a mutation entry (for the audit
  scope: one that drops the tenant predicate of the tenant-facing read).
- Revisit when a tenant asks for its own operators (a reseller) or when the user config level arrives.

## Amendment (23 Dec 2026): a generated reason for a low-risk tenant publish (items 4, 6, 7)

Decided by the owner on 22 Dec (adopted console design). Typing a reason for every small change trains admins to type
nothing useful; the audit still needs a reason that says what changed.

1. **When a typed reason is needed.** A tenant publish of a draft needs no typed reason when every change in it is to
   a key whose declared risk (item 7) is `low` or `medium`. It needs one when any change is to a `high`-risk key, or
   to a key with no declared risk, which counts as `high`, or any change that is not to a declared key (a screen
   change that ADR 030 decision 1 makes part of the same draft). A restore always needs one, whatever it changes,
   and so does every operator action (item 4). `PATCH /v1/settings` is unchanged.
2. **The server decides.** The kernel reads each changed key's risk from the loaded registry presentation at publish,
   in the publish transaction. It never takes the risk, or whether a reason is needed, from the request: a page that
   hides the reason box for a high-risk change is refused with `config.reason_required`, as today.
3. **The generated reason.** When no reason is typed and none is needed, the kernel writes one: the changed keys,
   sorted, in the form `changed: <key>, <key>`. It names keys only, never a value, so a secret key's change still
   holds no value (item 4). The version carries `reason_generated = true` (a column of `config_snapshots`, and of the
   audit row when the audit table lands), so history and the audit can tell it from a typed one and show it in the
   reader's language. A typed reason is kept as typed (trimmed), with `reason_generated = false`, even for a
   low-risk publish. No request sets the column.
4. **Checks.** Tests: a low- and medium-risk publish without a reason writes the generated text and the marker; a
   publish with one `high` key and no reason is refused; a key with no declared risk is treated as `high`; a restore
   without a reason is refused; a request field claiming the risk or the marker changes nothing. One mutation per
   refusal: drop the high-risk check, count a key of no declared risk as low, and let a restore through without a
   typed reason; each publish or restore then succeeds, and its test fails. The trail entry of a publish carries
   `reason_generated` too, so the trail tells the two apart before the audit table lands.
