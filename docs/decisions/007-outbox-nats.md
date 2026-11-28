# 007. Transactional outbox to NATS JetStream for events

- **Status:** accepted, amended 26 Nov 2026 (phase 1 on Postgres)
- **Date:** 2026-11-26

## Context

Automations, analytics, webhooks, audit and integrations all need every change, without loss and without dual writes.

## Decision

Every state change writes its event to an outbox table in the same transaction. A relay publishes to NATS JetStream with subjects partitioned by tenant and record. Consumers are idempotent. Event schemas are versioned and checked for compatibility.

## Alternatives considered

- Kafka: more operations for the same need at this scale.
- Publishing directly from handlers: lost events on crashes.

## Consequences

- At-least-once delivery: every consumer needs an idempotency key.

## Amendment (26 Nov 2026): no NATS in phase 1

In phase 1 the outbox relay delivers to the Postgres flow and timer runner and to the channel dispatcher directly,
without NATS JetStream (ADR 008 amendment). The outbox table and its at-least-once relay with idempotent consumers
stay as decided here; NATS is added when there is a consumer outside the main process (another service, a
warehouse feed, cross-region fan-out). The relay keeps a publish interface so adding NATS changes no producer.

## How it is enforced or revisited

Schema compatibility check in CI; per-record ordering tests.
