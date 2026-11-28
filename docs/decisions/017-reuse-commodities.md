# 017. Reuse commodity components

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Time spent on commodities is time not spent on what makes the product unique.

## Decision

Reuse: Zitadel (identity), Lago (usage billing), Unleash (feature flags), PowerSync (sync), Meilisearch (search, later), NATS, Restate, and evaluate Novu for message delivery behind the messaging port. Build: the agency model, the blueprint engine, Studio, Flows rules, Access compilation, guardrails.

## Alternatives considered

- Build everything: slower, more bugs.
- Buy SaaS for everything: cost and data residency issues.

## Consequences

- Each reused component sits behind a port or a thin wrapper so it can be replaced.

## How it is enforced or revisited

Licence check before adoption; listed in the dependency register.
