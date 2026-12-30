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
- **Always runs** (26 Dec 2026, k-background-check). A version may declare `always_runs: true`, for a duty rather than a
  convenience: the deletion of a sensitive document in time. Neither key may name such a flow
  (`config.flow_always_runs`, at the platform and in a pack upgrade too), and its runs do not read them, so a value
  stored earlier stops nothing. Live versions that run commands only: a person may always refuse a message.
  Such a flow also runs with its entity's module off, its commands included, and a schedule's firing reaches every
  record its filter selects, with no `automations.fanout_max` cut (26 Dec 2026, k-event-guests).

Narrower than the configuration audit above: only automations can be paused or shadowed; module timer jobs
cannot (they are not flows), and reconcilers with dry-run + diff are not built.

## Amendment (22 Dec 2026): a tenant turns flows off and changes their timing, inside limits the pack declares

A tenant's admin decides whether a reminder goes out and when (row bo-automations-config). `automations.paused` does
not fit: it is an operator's brake, and lifting it runs every held firing, late. Nothing lets a tenant move a
reminder from the day before to two hours before. The pack declares what a tenant may change; the tenant's choice is
two config keys, so drafts, publish, history, restore and the change log (ADR 029) cover it without new paths.

1. **Declared on the version.** An automation version may carry a `tenant:` block, part of its fingerprint (a
   change needs a new version):
   - `can_turn_off: true`: a tenant may turn it off (default false: a flow the pack needs, such as an applied
     cancellation, stays on);
   - for a `relative_time` trigger, `offset:` with a range per unit the tenant may use, for example
     `{ days: { min: -3, max: -1 }, minutes: { min: -720, max: -30 } }`. The declared offset is inside the range of
     its own unit. A tenant's value names its unit (`{ minutes: -120 }`), so a reminder declared as the day before
     can move to two hours before when the pack allows minutes;
   - for a `schedule` trigger, `at: { from, to }` (local times, the declared `at` inside) and `days: true` (the
     tenant picks the weekdays, at least one).
   Nothing declared means nothing changeable. A limit is checked at load like the rest of the version.
2. **Two tenant keys, tenant scope only.** Neither key has a platform or pack value: the ranges are the pack's,
   declared on the version.
   - `automations.off` (`flow_set`): flows whose live version declares `can_turn_off` only
     (`automations.not_optional` otherwise). Off is not paused: a due job of an off flow settles `skipped` with
     `automation.off`, read in the job's own transaction, and never runs later. Turning a flow back on changes
     the firings still to come, never the ones it skipped.
   - `automations.timing` (a new type `flow_timing`): per flow id, `{ offset }` or `{ at, days }`. Each field
     must be declared tunable and inside the live version's range (`automations.not_tunable`,
     `automations.timing_out_of_range`, with the range in the params).
3. **Applied in the transaction of the change, and checked again when a job runs.**
   - **Re-planned at the change.** A timing change re-plans, in the same transaction, the tenant's pending jobs
     of that flow. A relative-time job moves to `field + new offset`. The flow's pending schedule firing moves to
     the new time and days. Held, running and settled jobs are not touched. A re-planned instant already past runs
     at the next round, once, and its condition decides.
   - **Checked again when the job runs.** A relative-time job compares its instant with the one the timing in
     force gives, reading the timing in its own transaction, as the zone check does today (lesson C57). If they
     differ, it is skipped as stale (`automation.stale`) and its replacement is planned with the same code. So a
     record written in a transaction that read the old timing and committed after the re-plan still runs at the
     new time. The offset a job was planned with is kept for the trail only.
   - **At most one firing per flow and local date.** A schedule firing's key stays `sc/<id>/<date>T<time>`. A
     firing about to run does two things, in this order:
     1. It checks that its time and day are still the timing in force. If not, it is skipped as stale and its
        replacement is planned with the current timing (below).
     2. It takes the day: it inserts a unique row for tenant, flow and local date (`automation_days`) in the
        same transaction as its first page. If that row exists, it is skipped (`automation.already_fired_today`).
        Only a firing that ran, or is running, holds the day; one skipped as off, stale or held never writes
        the row.
     Only the first page does both. The later pages of a large firing (`Fanout` jobs, `<base>/after/<id>`) and
     the jobs per record neither check stale nor take the day: they belong to the firing that took it.
     - A failure rolls the row back with the page: a crash or a database error before the commit leaves the
       day free, and the retry of the same job (`run_in`) takes it and runs once.
     - Two firings of one day cannot both run: the second insert waits for the first page's transaction and
       then fails on the unique row, whatever their keys. They cannot both be skipped: the stale one is skipped
       by step 1 without touching the day, so the one in force takes it.
     The replacement of a stale firing is planned for today only when the stale firing was itself planned for
     today, today's row does not exist, and today's new time has passed: it runs at the next round, once, late.
     Otherwise it is planned for the next time to come. So a day the flow was never due on (published after
     today's time), or one whose firing was skipped as off, gets no firing. The replacement does this; the
     planner that runs every round still looks only after now.
     - A new time later than today's firing that already ran: nothing more today; the new time applies from the
       next day.
     - A new time earlier than now, before today's firing ran: today's firing runs at the next round, once, late.
     - A new time still to come: today's firing moves to it.
     A runner that raced the change leaves at most one firing a day, because only one insert of the day's row
     commits. Both orders are tested: the old firing still running when the new one starts (the new one is
     `already_fired_today`), and both due in one round after a pause (the old one is stale, the new one runs).
     A timing changed and changed back (or removed) before the firing gives back the firing it replaced: its key
     was skipped as stale, and the replacement makes it pending again (`REVIVE`, as for a record moved away and
     back), so the day is not lost. A timing change plans the next firing under the new timing for every pending
     firing, even one still in force: days changed to skip today and then back leave tomorrow's firing in force,
     and today's comes back beside it. A tenant time is compared with its range as a time, never as text (`1:00` is
     before `16:00`).
   - **Accepted:** a relative-time job is keyed by its instant, and a timing change re-plans only pending jobs.
     A reminder already sent at `-3` days, the offset then set to `-1`, is planned again when its record is next
     saved: it is sent a second time, at the new instant. The tenant chose the new offset after the first send;
     no record of sends across timings is kept for one reminder.
4. **The version still decides.** A job runs the version it was planned with.
   - **Timing:** a tenant value outside that version's range (a newer version narrowed it) is not used for it. The
     job keeps its declared timing and the trail says why (`automation.timing_ignored`). Once a narrower version
     is published, the jobs it plans use its declared timing where the tenant's value no longer fits; a job planned
     before keeps its own version, and so the timing that version allowed.
   - **Before the upgrade:** a pack upgrade's dry run checks the stored values against the candidate's live
     versions. A timing outside a candidate's range is its own finding, `upgrade.timing_out_of_range`, with the
     field and the new range; a flow the candidate no longer lets a tenant turn off is `upgrade.value_refused`
     with the cause `automations.not_optional`.
   - **Off:** `automation.off` applies to a job only if the job's own version declares `can_turn_off`. A version
     that dropped it (the flow became mandatory) runs, whatever the stored value lists, and the settings page shows
     the value as ignored for that flow.
   - **Re-planning a record:** a job skipped with `automation.off` is never revived. The re-plan that makes a
     skipped job of the same key pending again (`REVIVE`, when a record moves away and back) leaves it alone, so
     an off firing never runs later.
5. **Read for the console.** `GET /v1/settings/automations` (Cedar `view` on `Settings`) lists each flow with
   its label, live version, trigger kind, what is changeable and its range, the declared and effective timing,
   and whether it is off, paused or in shadow, and at which level (paused: platform or tenant; shadow: also the
   version's own `mode`; an `automations.off` entry the live version ignores is shown as ignored), with the
   tenant's settings version a write starts from. A timing change in a draft also says how many
   pending jobs would become due at once on publish, so moving a reminder earlier shows its burst before it
   happens. Writes go through `PATCH /v1/settings` and the settings draft like any key. Turning a module off
   (`modules.enabled`) already stops its flows' pages and actions; this amendment does not change that.

Tier 1 (messaging send rules, integrity). Each wall has a test and a mutation entry that removes it:
- a flow whose live version does not declare `can_turn_off` cannot be turned off;
- an off flow's due job is skipped, and turning the flow back on, or moving its record away and back, does not
  run it;
- a job whose own version does not declare `can_turn_off` runs even when the stored value lists the flow;
- a timing outside the declared range, in an undeclared unit, or for a field not declared tunable is refused;
- a timing change re-plans the pending jobs of that flow, in the transaction of the change, and only that
  tenant's;
- a relative-time job compares with the timing in force when it runs: a record written against the old timing
  runs at the new one, never twice;
- a schedule fires at most once per flow and local date, whatever the order of the change and the runner: the
  day's unique row is taken before the run, after the stale check. The test runs both orders: an old firing
  still open while the new one starts (one runs), and old and new due in one round (the new one runs, the old
  one is stale, the day is not lost). The day is taken in the first page's transaction: a firing that crashes
  before its commit runs once on retry, and a firing of two pages reaches both. A stale firing's replacement
  runs today only if the stale one was planned for today: a flow published after today's time, or one skipped
  as off today and turned on later, does not fire today;
- a job never runs at a timing its own version does not allow.

## How it is enforced or revisited

Replay tests of recorded runs in CI; in-flight counts per version in Studio.
