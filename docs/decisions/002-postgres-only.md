# 002. PostgreSQL as the only operational database at first

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Each extra database adds operations, failure modes and consistency problems. The platform needs relational data, custom fields, search, vectors and tenant isolation.

## Decision

PostgreSQL only: relational tables, JSONB for custom fields, row-level security, full-text search, pg_trgm, pgvector. Analytics run on a separate copy (013). Add another store only when a measured need appears.

## Alternatives considered

- MongoDB for flexible fields: loses relational integrity and RLS.
- Elasticsearch from day one: second source of truth for permissions.

## Consequences

- One backup, one restore, one transaction boundary.
- JSONB custom fields need a promotion path to real columns when filtered often (see 011).

## How it is enforced or revisited

Revisit when search or analytics latency budgets are missed in measurements.
