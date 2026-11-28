# 008. Restate for durable workflows and automation timers

- **Status:** accepted, amended 26 Nov 2026 (phase 1 on Postgres)
- **Date:** 2026-11-26

## Context

Flows wait minutes or days, must survive restarts and deploys, and must be versioned while runs are in flight.

## Decision

Restate for durable execution. Published automation versions are immutable; each run is pinned to its version. Two timer kinds: fixed durations and wall-clock in a time zone. Steps carry idempotency keys; sends have an explicit 'result unknown' state reconciled from provider webhooks.

**Added 26 Nov 2026 (feature audit):**
- **Derived statuses** (domain model §8) are materialised by timers at known instants (start, start + N, end) and
  on participation events, so lists stay indexable; the rule is CEL with a precedence order.
- **Windowed conditions** ("2 in a row", "4 of the last 8 cancelled") use declared rolling counters per record,
  updated idempotently from events (a replayed event never counts twice).
- An **inbox** kernel service (per recipient, module, read state, deep link, counters) sits beside external
  channels; external channels honour per-environment sandboxes (ADR 023).

**Added 26 Nov 2026 (configuration audit):** safe rollout of automations: a flow version can run in **shadow** (records
what it would do, does nothing), any flow type can be **paused** platform-wide or per tenant, and reconcilers run as
**dry-run + diff** before they act. Kill switches are declared config (ADR 024), not environment variables.
Schedules carry a time zone (the tenant's or the record's), never the server's.

## Alternatives considered

- Temporal: proven, heavier to run.
- Cron and retry tables: fragile.

## Consequences

- Old engine deployments stay until their runs drain.

## Amendment (26 Nov 2026): phase 1 on Postgres

Phase 1 runs flows and timers on Postgres only, behind this ADR's interface (flow declaration, start, signal,
timer, step with an idempotency key): a transactional outbox, a timer/job table claimed with leases and
`FOR UPDATE SKIP LOCKED` (each row fires once even with several instances; expired leases are reclaimed),
idempotency keys on every step and send, and pinned flow versions. Rollout rules are unchanged (shadow mode, pause
per tenant and platform-wide, schedules with a time zone). Restate replaces the implementation, not the interface,
when flows wait for external signals across days at volume, or when claim latency or lock contention exceeds a
declared budget. Check: `two_instances_fire_each_timer_once`. Detail: `docs/planning-module.md` §5.3.

Built (branch feat/automations-timers, `docs/automations.md`): automations are declared in the pack
(`automations.yaml`: closed triggers, CEL conditions, blueprint commands and message steps as actions), run as
declared system principals with their own Cedar role, and are published with the pack: a version is immutable
(fingerprint lock) and a job runs the version it was planned with. Due times are on the database clock.

Built (branch feat/automations-jobs, `docs/automations.md`, lessons auto-jobs-1 to auto-jobs-10):
- **Module timers on the job table.** The blueprint's derived-status and alert instants are jobs of kind `timer`,
  planned in the transaction of the write that sets them, keyed by (kind, record, instant). The module runs them
  through the `TimerHandler` port with a unit of work bound to the job's transaction, so its writes commit with the
  job's guarded completion. The in-process timers adapter is gone.
- **Pause.** `automations.paused` holds a flow's due runs (`held`, never claimed, attempt given back); resuming makes
  them pending, so each runs once, late. A paused schedule keeps planning its firings (one job per firing): after a
  long pause each held firing runs once, late, and its condition (evaluated then, on the record as it is) decides.
- **Shadow.** `mode: shadow` on a version, or `automations.shadow` per tenant or platform-wide: the actions run with
  every check inside a savepoint that is rolled back, and the trail records what they would have done.
- Both keys are `flow_set` values: automation ids only, additive across levels (a tenant can add a flow, never
  lift the platform's).

Narrower than the configuration audit above: only automations can be paused or shadowed; module timer jobs
cannot (they are not flows), and reconcilers with dry-run + diff are not built.

## How it is enforced or revisited

Replay tests of recorded runs in CI; in-flight counts per version in Studio.
