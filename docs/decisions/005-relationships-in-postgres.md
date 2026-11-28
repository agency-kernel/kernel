# 005. Relationship and org-tree facts in Postgres first

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Scopes like 'my sites', 'my students' and 'my children' need relationship facts; Cedar has no relationship store.

## Decision

Relationships, memberships and the org tree live in Postgres (closure table for the tree). They are loaded as entity slices for Cedar decisions and joined in list filters. Revocations bump a version token used to invalidate caches.

## Alternatives considered

- SpiceDB/OpenFGA now: another stateful service before the need is proven.

## Consequences

- Deep or cross-service graphs may outgrow this; the access layer hides the store so it can be swapped.

## How it is enforced or revisited

Revisit when graph queries exceed latency budgets or cross-service checks appear.
