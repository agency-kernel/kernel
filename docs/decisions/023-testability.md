# 023. Testability is an architecture rule

- **Status:** accepted
- **Date:** 2026-11-26

## Context

In the audited product, reminder and absence journeys could not be tested (no clock control), seeds used shortcut
endpoints, test environments could message real people, and about 15 access-scope bugs were found only by
hand-written probes.

## Decision

Non-production tenants get, from the kernel:
1. **A controllable clock** per tenant (offset and fast-forward), honoured by Restate timers and derived statuses.
2. **Channel capture**: every messaging, SMS, push and CRM adapter has a sandbox mode with a recipient allow-list;
   messages are captured and readable through a test API instead of being delivered.
3. **Scenario seeding through real commands** (no shortcut endpoints): named scenarios such as "ready provider",
   "family with child", "pair with series", "meeting in progress".
4. **Generated scope tests**: for every list query and command, cross-tenant probes and same-tenant probes (same role,
   other relationship), generated from the Cedar schema.

**Added 26 Nov 2026 (configuration audit):** extends to production. A **synthetic flag** on Party and Account is set
only by an audited privileged command; synthetic records are excluded from metrics, billing, claims and CRM sync,
their messages go to channel capture even in production, and purge is an authenticated, audited command limited to
synthetic records.

## Alternatives considered

- Test hooks per module: they drift and leak into production.

## Consequences

- The test API is compiled out of production builds and refused by production tenants (fitness function).

## How it is enforced or revisited

ADR 014 fitness functions: production build has no test API; every adapter passes the sandbox conformance test; the
generated scope suite runs on every PR.
