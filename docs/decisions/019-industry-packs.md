# 019. Industry packs as bundles on the core model

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Agencies of the same industry share most needs; starting each from scratch wastes time.

## Decision

An industry pack is a versioned bundle of blueprint overlays, roles, flows, document templates, report forms and labels on top of the core model. Agencies start from a pack and overlay their own changes. Packs upgrade like the core, with conflict reports.

## Alternatives considered

- Per-agency setup from scratch.

## Consequences

- Pack versions need their own upgrade path.

## How it is enforced or revisited

Golden tenants include at least two different packs.
