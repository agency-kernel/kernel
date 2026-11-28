# 014. Architecture rules as automated fitness functions

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Architectures erode one shortcut at a time, especially with many contributors and coding agents.

## Decision

Every architecture rule is an automated check at compile time, pull request, preview or runtime: crate boundaries, RLS on every table, no route without an action, cross-tenant tests, migration lint, API and event compatibility, adapter conformance, UI lint, golden tenants, performance budgets, plugin limits, automation checks, no privilege escalation, secrets only as vault references, and the no-hard-coding rules (020). Exceptions need a decision record and an expiry date.

## Alternatives considered

- Code review only: does not scale and misses drift.

## Consequences

- Checks are code too and need maintenance; reviewed every quarter.

## How it is enforced or revisited

The gate itself; open exceptions listed on every run.
