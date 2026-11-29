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
who also holds a wider membership of another role is a coordinator of that site only. A policy reading a role the
caller does not hold errors, and an error denies; publishing probes every role a set names alone, so such a set is
refused at publish.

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
