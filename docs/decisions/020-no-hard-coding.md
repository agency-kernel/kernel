# 020. The core never knows an agency

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Hard-coded agency details are the main way flexible platforms decay.

## Decision

Forbidden in core and module code: role names, status lists, tenant ids or names, user-facing text, colours and logos, provider SDKs outside adapters, fixed time zones, currencies or locales, business numbers (delays, thresholds). They live in Access, blueprints, translations, theme tokens, adapters and settings.

## Alternatives considered

- Rely on review.

## Consequences

- Some literals need an allowlist with expiry.

## How it is enforced or revisited

Lint and grep checks in the pull request gate for each forbidden category.
