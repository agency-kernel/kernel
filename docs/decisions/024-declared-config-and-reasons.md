# 024. Every config key and every refusal is declared

- **Status:** accepted
- **Date:** 2026-11-26

## Context

The configuration audit (`docs/config-blind-spots.md`) found settings and flag tables nobody reads, business rules
(thresholds, kill switches, dry-run flags) in environment variables, most per-tenant config columns unread, and
hundreds of free-text errors that clients match by regular expression.

## Decision

1. **Config registry.** Every config key is declared once: owner module, type, default, allowed scope levels
   (platform, pack, tenant, org unit, user), whether it is secret, and at least one consumer. Values come only through
   overlays (ADR 011). Environment variables hold infrastructure and secrets only, never business rules. A duration
   is an `int` key that declares its `unit` (seconds, minutes, hours, days; amendment of 25 Dec 2026, G-PCL-30): a key
   named for a unit (`..._minutes` or `....minutes`) must declare that one, and the settings document serves it, so a
   screen shows and takes the value in a unit people read while the stored value stays in the key's unit. A rate
   (`identity.redeem_per_minute_subject`: so many per minute) is a count, not a duration, and declares none.
2. **Refusal codes.** Every rule, guard, validation and access denial returns a stable reason code, a translation key
   and typed parameters (for example `series.after_period_end {period_end}`). Legacy codes keep aliases. A code may
   be declared `retryable` (409 or 503 only: the same request may pass when sent again, e.g. `write.contended`); the
   edge then adds `"retryable": true` to the problem body.
3. **Every refusal at once** (amendment of 27 Nov 2026, planning step 5). A write answers all the refusals of the
   check stage that refused it, not the first: its fields and inputs (422, checked before the record is read), its
   guards (409), its locks (409) or its record rules (422 ones first). Stages keep the order 422 inputs, 404, 409
   state, 403 access, then the rules on the row as written. The problem body keeps `code`, `params` and `status` of
   the first refusal and lists every one in `errors` (`[{code, params, status}]`, the first included); an undeclared
   code among them makes the whole answer internal. A dry run (preview) answers exactly like the write.

## Alternatives considered

- Free-form settings tables: they fill with keys nobody reads.

## Consequences

- Adding a setting is a small code change (declare it, consume it). That friction is intended.

## How it is enforced or revisited

Fitness functions (ADR 014): build fails on an undeclared key read, on a declared key with no consumer, on a
business-rule name in the environment schema, and on an error thrown without a reason code.
