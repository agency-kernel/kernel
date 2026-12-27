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

**Amended (24 December 2026).** At least once holds for consumers of ours, which are idempotent. A
message to a person goes to a provider that is often not: there the outbox is at most once, unless the adapter says
the provider never got it. A send whose end is not known, after a crash too, is looked up and never repeated blindly
([messaging.md](../messaging.md)). The price is a message that ends `dead` when nobody can tell.
Only the provider that got the message is asked. Another account at the same provider is not told apart here, so an
adapter whose answer depends on the account says that it cannot tell.
Rows from before this change carry no "result unknown": the dispatchers are stopped (they finish the row in hand)
before the first version with it starts. One that crashed just before is sent again, as it always was.
