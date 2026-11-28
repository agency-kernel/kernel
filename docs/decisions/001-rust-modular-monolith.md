# 001. Rust modular monolith for the core

- **Status:** accepted
- **Date:** 2026-11-26

## Context

The core must be reliable for many tenants at low cost per tenant, and its rules must hold as the team and the agents writing code change.

## Decision

Rust (Axum, Tokio) in one deployable binary, split into a Cargo workspace: `kernel-api` (public traits and types), `kernel` (implementation), one crate per module, one per adapter. Modules depend only on `kernel-api`. They may also depend on `manifest`, which is a pure loader (no kernel, no database).

## Alternatives considered

- Node/NestJS: faster start, weaker compile-time guarantees, higher memory per tenant.
- Microservices from day one: network boundaries before the domain is understood; more ops.

## Consequences

- Compile times and a steeper learning curve; mitigated by keeping plugins and front ends in other languages.
- Crate boundaries make the dependency rule checkable at build time.

## How it is enforced or revisited

`arch-check` task fails on any crate edge not allowed by the rule (see 014).
