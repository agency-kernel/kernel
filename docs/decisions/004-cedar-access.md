# 004. Cedar policy language for permissions; roles as tenant data

- **Status:** accepted, confirmed by spike S2 (26 Nov 2026)
- **Date:** 2026-11-26

## Context

Roles, scopes and field visibility must be configurable per agency, testable, and explainable. Hand-written checks drift.

## Decision

Code defines the action vocabulary. Agencies define roles from structured inputs in Studio; these compile to Cedar policies validated against a schema. One decision drives route checks, list filters, field visibility and navigation. List filtering uses Cedar's typed partial evaluation (`cedar-policy =4.15.0`, `tpe` feature): residual policies are translated to SQL, permits OR-ed and forbids subtracted, hierarchy answered by closure tables. Roles whose residuals contain shapes the translator does not know are rejected when published. RLS always applies as the second wall.

**Added 26 Nov 2026 (feature audit):**
- Every command carries **actor** and **subject**; policies see both. Commands can be declared `subject_only`
  (signature, sworn statement, consent, own decision): staff acting on behalf can fill steps, never these.
- Two more principal types: a **profile session** (a related Party, such as a child on a shared device, opened from
  a signed-in account with a server-checked PIN, attempt limits and lockout) and a **guest** (short-lived, signed,
  scoped to one record, such as a video room).
- Same-tenant scope tests are generated from the schema (ADR 023): about a third of the audited product's known
  bugs were same-tenant scope bugs (a parent listing other families' sessions).

**Added 29 Nov 2026 (role-scoped principal):** a scope belongs to its role. The principal carries, per role it holds,
the union of the scopes of its memberships *with that role* only, as the role entity's `scope` attribute (built per
request for the caller, so `Role::"coordinator".scope` is the caller's scope as a coordinator); there is no
all-roles union on the user. A policy that pairs a role with a scope reads that role's own scope
(`principal in Role::"coordinator"` with `resource.site in Role::"coordinator".scope`), so a coordinator of one site
who also holds a wider membership of another role is a coordinator of that site only. Reading a role the caller
does not hold has no value: on the list path (typed partial evaluation) that role's scope is unknown and the residual
is refused as untranslatable; only a concrete decision (the settings check) errors, and an error denies.

**Added 29 Nov 2026 (role-scope follow-ups):**
- A role's attributes are read only under that role's own head. A role literal may appear in a policy body only as
  `principal in Role::"x"` (or a set of them) or as the left side of `.scope`, `.children` or `has` when the head is
  `principal in Role::"x"`; in any other position (another role's attribute, a literal inside a record, a set or an
  `if` and read from there, a comparison) the set is refused when it is loaded or published
  (`access::roles::check_role_attrs`, on the parsed policies). Probes alone
  could not refuse it: a guarded read (`|| (principal in Role::"tutor" && resource.site in Role::"tutor".scope)`)
  leaves nothing unknown for a caller holding one role.
- Children belong to their role like the scope: `Role::"parent".children` is the union of the caller's parent
  memberships' `children` only; a staff membership listing children makes nobody a parent of them. System-role rows
  give neither scope nor children. There is no `principal.children`.
- Acting for someone (`check_acting_for`) stays role-independent by design: the subject must be listed as a child on
  any of the caller's non-system memberships, or hold a delegation to the caller. It decides only *whether* the
  caller may act for the subject; *what* they may then do is still the policies' answer for the caller's own
  principal, so it lends no role anything.
- A role whose own policies are not limited to a unit (`access::roles::unit_unlimited_roles`, derived from the live
  policy set: a permit on an org-located entity type whose condition does not tie a resource attribute to the
  caller, through the role's scope or children or equality with the principal; conservative, unknown shapes count
  as unbounded) is handed out tenant-wide
  only (kernel `reach`): the one granter membership must manage every org unit, or hold a role that is itself not
  limited to a unit. Such a permit charges the role its head binds; with no role in its head, the roles its body
  requires (`principal in Role::"x"`), or every ranked role when it tests roles any other way (negated, in `unless`
  or an `if` condition, `principal in` data). A body testing no role at all is a baseline every member holds,
  granter included, so it charges no role, but only while members hold it alike: if a forbid that tests a role can
  apply to the same entity type (`is` that type, `All`, or an unrecognised shape), or the body reads the caller
  beyond `principal.tenant` and `context.now`, it charges every ranked role. The baseline rule rests on the user
  entity having only `tenant` and the context only `now`; a new principal or context attribute is charged until
  this rule is revisited. In the tutoring pack that is the manager and the remote coordinator, so
  a site coordinator cannot make a remote coordinator although it ranks below them.

## Alternatives considered

- OpenFGA or SpiceDB for everything: excellent for relationships, weaker for attribute conditions and field rules.
- Hand-coded RBAC: fast to start, impossible to configure per agency.

## Consequences

- S2: 0 differences between SQL lists and per-record decisions over 2 M decisions (20 principals × 100,000 records), 0 cross-tenant rows, translation 0.29 ms p50 / 0.84 ms p95 uncached. See `spikes/s2-cedar/RESULTS.md`.
- The feature is experimental: the version is pinned and the S2 property test runs in CI on every Cedar upgrade.
- The translator returns always / never / conditional plus a condition tree, so our own planner could replace TPE later without changing callers.
- Admins never write free-text policy; only structured role inputs.
- References follow the target's view: a `ref` field may only point at a record the caller can view, and a target
  outside it is "not found" (404), existing or not. Org units are records too (the pack's org-unit entity), so a
  caller's org reach is a declared view policy, not a kernel special case.
- A reference's stored label (read model, H8) is a copy of the target's display and never shows more than the
  target would: on every read it is returned only when the target is in the reader's view (the same residual as
  the target's own list), else null, and search, filter, grouping and sort use that masked value. The reference
  itself (the id) stays a field of the referencing record. Computed columns may not read labels, since a stored
  generated value cannot be masked per reader. Counts of related records are counted under the caller's view of
  the related entity.

## How it is enforced or revisited

Policy tests and analyzer in CI; cross-tenant tests generated per endpoint; decision logs for allow and deny.
