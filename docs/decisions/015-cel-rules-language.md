# 015. CEL as the single rules expression language

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Visibility, validation, computed fields, flow conditions, pricing and access conditions all need expressions. Several mini-languages would diverge.

## Decision

Common Expression Language (CEL) everywhere, type-checked against the tenant's compiled blueprint schema, sandboxed, with cost limits. Studio offers a builder that writes CEL. A Rust CEL implementation is evaluated during the first spikes.

## Alternatives considered

- JSON Logic: verbose, untyped.
- A custom DSL: maintenance burden.
- Embedded JavaScript: unsafe, slow to sandbox.

## Consequences

- Very complex logic moves to plugins, not to longer expressions.
- Computed read-model columns (blueprint `read_model.computed`) use a closed subset of CEL, typed at load and
  compiled to a database-generated column, so lists filter and sort on them in SQL with one evaluator (the
  database). Anything outside the subset is a load error (`manifest::expr`).

## How it is enforced or revisited

Expressions are type-checked at publish; unit tests per expression in config tests.
