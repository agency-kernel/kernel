# 013. DuckDB on Parquet as the per-tenant analytics copy

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Agencies want to explore their data and ask questions without touching production.

## Decision

Events flow from NATS into per-tenant Parquet files queried by DuckDB, with a documented semantic layer. Plain-language questions are turned into SQL limited to the tenant's data. Personal fields follow retention and anonymisation rules.

**Added 26 Nov 2026 (configuration audit):** a **metrics catalogue**: every KPI has one definition (CEL/SQL over typed
queries, declared time zone for "today", exclusions such as synthetic records) compiled to both the UI tiles and the
analytics copy, with a parity test. Reports never re-implement an app rule in their own SQL.

**Amended by [ADR 025](025-metrics-catalogue.md) (spike S8):** the catalogue is defined there; analytics runs first as
views on a Postgres read replica, and this DuckDB copy follows, fed from the same compiled views.

## Alternatives considered

- Querying production: performance and security risk.
- ClickHouse now: more to operate; possible later.

## Consequences

- Freshness is near real time, not instant.

## How it is enforced or revisited

Tenant scoping tests on the analytics layer.
