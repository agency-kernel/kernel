# Automations and durable jobs

Planning-module step 2 (§5.3), ADR 008 and 007 amendments: phase 1 runs automations and timers on Postgres only, no
NATS and no Restate, behind the ADR 008 interface (declaration, timer, step with an idempotency key, pinned
version). Code: `crates/kernel/src/automations/` (planning, runner, time rules) on the generic lease core
`crates/kernel/src/lease.rs`. Findings: [lessons.md](lessons.md) (folded) and [lessons.d/automations-jobs.md](lessons.d/automations-jobs.md).

## What an automation is

Config, never code. The pack declares them in `packs/<pack>/automations.yaml`:

```yaml
format: automations/1
principals:
  - { id: planning, label: principal.planning }
automations:
  - id: requested_cancellation
    version: 1
    label: automation.requested_cancellation
    run_as: planning
    trigger: { record_changed: { entity: occurrence, fields: [data] } }
    when: "has(record.data.cancel_requested) && record.data.cancel_requested == true"
    actions:
      - command: { name: cancel, inputs: { reason: beneficiary_unavailable } }
```

- **Triggers** (closed list): `record_created { entity }`, `record_changed { entity, fields? }`,
  `state_entered { entity, states }`, `relative_time { entity, field, offset: { minutes | days | before | after }, where? }`,
  `erase_asked { entity }` (someone asked to erase the person the record is about, ADR 048: once for each request, and
  not when it was called off before the job ran; its payload alone may read `event.due_at`, the day the erase begins),
  `schedule { at: "HH:MM", days?, for_each: entity, filter?, settings? }`. `counted
  { entity, by, rules }` ("N in a row, or N of the last M" below). Anything else is a load error.
- **Delay as a setting** (`before: <key>`, `after: <key>`): the minutes an `int` key with a `min` of 0 or more gives, so
  each agency chooses how long before or after, inside the key's limits, and never on which side. Changing the setting
  re-plans every pending job in the same transaction; what already ran is not run again.
- **Fixed values** (`where: { meeting_type: [welcome] }`, relative times only): a job is planned for these records alone.
  Only a text field that no write changes after creation may be named (a lock that always holds, a lifecycle variant's
  field), since it is read once.
- **Fan-out filter** (`filter`, schedules only): CEL over `record` and `now` (the firing's instant, the same for
  every page) in a subset that compiles to the typed list filter of [filters.md](filters.md), so a firing reads
  only matching rows, in SQL, under the principal's view rule, and `automations.fanout_max` counts matching
  records only. The subset: `record.f == v`, `!= v`, `in [..]`, `!(record.f in [..])`, `>= x`, `< x` (on int fields
  `>` and `<=` too), `== null`, `!= null`, joined by `&&` and `||`; `v` a literal, `x` a literal, `now` or
  `now ± duration('..')`. Checked at load: type-checked against the entity's fields (ADR 015), inside the subset,
  fields in the entity's `list.filter`; then the kernel checks it against the table's filter contract (closed
  lists, references, value types, `records.filter_max_*`) when the host starts (`Kernel::check_fanout_filters`).
  The `when` condition still runs per record. A count the list filters on (`record.tutorials_attended`) may be compared,
  under the principal's own view of what is counted: one that may not read those records counts 0, and nothing says so,
  so test the rule with its principal. **`settings`** (`{ sessions: person.sessions_to_active }`) names
  `int` keys a tenant may set; the filter reads them as `settings.<name>`, at each page of the firing.
- **Mode** (`mode`, optional): `live` (default) or `shadow`. Part of the version, so going live is a new version.
- **Condition** (`when`, optional): CEL over `record` (the record's fields), `related` (a parent of the record through a
  `read: kernel` relation of its blueprint, `related.occurrence.status`; never a list, never an internal field), `event` (`kind`, `fields`, `from`,
  `to`, `at`, and for record events `actor`: who made the write, so `event.actor == record.provider_id` tells a
  provider's cancel from a staff one; and, for a write made by a command's cascade, `cascade`: that command as
  `<entity>.<command>`, absent otherwise, so `has(event.cascade)` lets a pack tell people once of an ended pair and
  not once per session it cancelled; `follow` for a record that moved with the one it follows, ADR 046) and `now` (the tenant's clock). It is evaluated when the job runs, on the record as it is then. A
  result that is not a boolean, an unknown field or an interpreter panic dead-letters the job with
  `automation.condition_error`; it is never a silent false.
- **Too often** (`repeated: { by, at, except?, count, days }`, optional): the run goes on once the records with the same
  `by` reference whose `at` is within the last `days` are `count` or more, its own among them. They are counted as the
  kernel, so one archived since still counts; `except: { field, key }` leaves out those whose field (or stored label)
  holds a value of a `text_list` key. Once a run has acted for a `by`, none does again for it within `days`
  (`automation.count_not_reached`), whatever order the records were committed in; a shadow run acted for nobody.
  `count` and `days` name `int` keys, so each agency chooses; at a count of 0 it never runs.
- **N in a row, or N of the last M** (`counting`, beside `automations`, and the trigger `counted`):

  ```yaml
  counting:
    - id: pair_cancels
      entity: occurrence                 # what is counted
      of: engagement_id                  # for which record: the automation runs on that one
      only_for: { delivery_mode: [remote] }   # of that record: for any other nothing is planned
      order: starts_at                   # the order they stand in, those still to come included
      counts: { status: [cancelled] }    # text fields and values; `skips`: neither counted nor ending a run
      run_by: { command: cancel, field: provider_id }   # only when this person of the record counted for ran it
      put_away: { status: [archived] }   # where the history alone says who ran it, if anybody did
      rules:                             # of several reached at once the first is told, the others count as told
        - { id: window, count: <key>, among_last: <key> }   # among the last that have begun
        - { id: in_a_row, count: <key> }                    # with nothing kept between them
  automations:
    - trigger: { counted: { entity: engagement, by: pair_cancels, rules: [window] } }
  ```

  It is looked at when a write makes a record count, and when each one's time in the order comes. A run that holds one
  already told of is not told of again; a window is told of again once it went below its number
  (`automation.count_not_reached` otherwise). What was told of is kept for each automation (`counts_told`, ids only), and a
  shadow run keeps nothing. They are counted as the kernel, at most 60 on each side of now, by an index on
  `[tenant_id, of, order]` that the loader asks for. The numbers are `int` keys up to 60, so each agency chooses; at a
  count of 0 a rule is off, and "3 of the last 2" reads as 3 of the last 3. A counted field may be internal: who learns of the count is the pack's to say, by the
  recipients of the message. A changed number is seen at the next of these moments. An automation that begins, or is asked
  for, later tells once of what is already so.
- **Settings of the condition** (`settings`, optional): `{ low: report.low_rating_max }` lets the condition read
  `settings.low`, the agency's value when the job runs. Every name it reads is declared, every declared name is read, and
  the key is an int, bool, text or text_list one that a tenant may set.
- **Internal** (`internal: true`, optional): the condition reads internal fields of its own record (ADR 004 field masks), and the
  trigger may follow them.
  What such a run says is hidden with them: its entries are in the record's history only for who may `view_internal` the
  record, its messages reach only them (judged when each is sent, like the right to view the record) and show only to them
  in the inbox, the failed messages and a connection's log, and it runs no command and writes to no `address` of its
  record. The condition is judged when the job runs, not again when a message held until morning is sent. Without it, a condition reading an internal field is refused at load, and so is `internal` on a condition that
  reads none.
- **Actions**: `command: { name, inputs }` (a blueprint command whose `by` includes `flow`, with the inputs it
  declares: required ones given, each value of its type and options) and `notify: {...}` (a message
  step, same shape and checks as a blueprint timer's `notify`, and `recipients` for several people (`staff` takes its roles from the step, `roles`, or from an agency setting, `roles_key`)
  ([messaging.md](messaging.md)); outbox flow `automation.<id>`, step
  `v<version>.<notify id>`).
- **Principal** (`run_as`): a declared system principal. It acts through the kernel's one door with the cause
  `flow` and the Cedar role `system_<id>`, and only that role: its rights are the policies naming
  `Role::"system_<id>"` in `access/policies.cedar`. The trail records the principal's actor id
  (`kernel::automations::principal_actor`, stable, derived from the id). No user ever holds a `system_` role:
  membership rows and host directory entries naming one are ignored.

Load-time checks (`manifest`): every entity, field (type included), state, command, principal, template, channel
and purpose resolves; commands allow the flow cause; conditions parse (a parser panic is a refusal); offsets have
exactly one of `minutes` or `days`; `at` is `HH:MM`; principal ids are not cause names.

## Versions are immutable

Several versions of one automation may be listed; the highest is live. `packs/<pack>/automations.lock` (and `messaging.d/<id>.lock`) pins each
listed version's fingerprint (`manifest::check_automation_lock`, test `automation_versions_match_the_lock`): a
definition changed under the same version is refused (`changed without a new version`); a new version is added to
the lock with `MANIFEST_WRITE_LOCK=1 cargo test -p manifest lock`, which never rewrites a locked line. A job copies
the live version (`jobs.spec`) when it is planned and always runs that copy: publishing version 2 changes new jobs
only. Keep an old version listed until its jobs have run, so its message steps stay declared for the dispatcher.

Once a version is not listed any more, nothing says whether its condition read an internal field: its old runs stay in a
record's history only for who may `view_internal` the record.

## The job table

`jobs` is a kernel tenant table (catalog, generated into `crates/kernel/generated/tenant_tables.sql` and created by
the frozen `0002_tenant_tables.sql`; closed lists and the lease invariant in `0004_automations.sql`):

| Column | Meaning |
|---|---|
| `kind` | `run` (one version on one record), `fanout` (a schedule firing, a page of records), `timer` (a module timer, below) or `bulk` (a bulk command, below) |
| `flow`, `version`, `spec` | the automation and the pinned copy of its version |
| `job_key` | unique per tenant (`jobs_once`): planning the same run twice adds nothing |
| `entity`, `record_id` | the table and record a `run` acts on |
| `event` | what caused the job (typed `JobEvent`) |
| `depth` | how deep in a chain of automations the job is |
| `state` | `pending` → `running` (leased) → `done`, `skipped` or `dead`; `held` while its flow is paused |
| `planned_at` | when the job was meant to run; claims take due jobs in this order (`LeasedTable::ordered_by`) |
| `attempts`, `next_at`, `lease_owner`, `lease_until`, `reason` | the lease core's columns |

Job keys: `ev/<automation>/<kind>/<record>/<event id>` for record events, `ev/<automation>/<request>/<person>` for an
asked erase, `rt/<automation>/<record>/<instant>` for
relative times (by instant, not version: saving the record again or publishing a version adds no second run for the
same instant), `sc/<automation>/<local date and time>` for a schedule firing (a zone change does not fire the same
local time twice), `.../r/<record>` for its per-record jobs and
`.../after/<last id>` for its next page.

## Planning

- **Record triggers** are planned by the write itself, in its transaction (`Kernel::plan_on_write`, called from
  create, update and command): a write that rolls back plans nothing, and nothing runs before it commits (C2).
  Event jobs are due at once (`next_at` is the epoch, so no clock decides) and are taken in `planned_at` order with
  every other job, so a burst of them cannot starve a reminder that was due earlier.
- **Relative times** are planned when the record is created or the field changes, at `field + offset` in the
  tenant's zone (`tenant.time_zone`). A job whose instant no longer matches the record when it runs is skipped
  (`automation.stale`); the write that moved the field planned the new one.
- **Schedules** are planned by the runner, one firing ahead, each round. A firing plans jobs for at most
  `automations.fanout_max` records, a page (`automations.fanout_page`) at a time; the page past the cap is dead with
  `automation.fanout_capped`. An `always_runs` flow has no such cap, and runs with its entity's module off.
- **Zone changes**: changing `tenant.time_zone` re-plans every pending relative-time job in the new zone, in the
  transaction of the change (`Kernel::on_tenant_setting`). Missed firings while no runner ran
  collapse into the one already planned (it runs late, once).
- **Chains**: writes made by a job plan jobs one level deeper. At `automations.max_chain_depth` they are planned
  `dead` with `automation.chain_too_deep`, so automations cannot trigger each other without end. The key is a
  `ceiling`: a tenant can lower the platform value, never raise it, and like every int key it has declared bounds.

## Module timers

The derived-status recomputations and alert timers a blueprint declares (`derived.at`, `timers`) are durable jobs
of kind `timer` on the same table (migration `0005_jobs_follow_ups.sql`). The kernel plans them in the
transaction of the write that sets their field (create, or an update that sets it), at `field + offset_key`
minutes, keyed `tm/<kind>/<record>/<instant>`. The instants are the record's own: the derived status of its
lifecycle variant, each `at` a timestamp field or a declared instant (field plus or minus its configured offset),
resolved with the manifest's rules (`Blueprint::variant_for`, `derived_of`, `instants`): a rolled-back write plans nothing, saving the same instant again adds
nothing, and nothing is held in a process, so a restart loses none. Job kinds come from the blueprint
(`Blueprint::derive_job`, `timer_job`), and the module declares them in `provides.jobs`.

The module runs them through the `TimerHandler` port: the runner claims a due timer job under its lease, opens its
transaction as the tenant's timer principal, checks the record is visible, and calls the handler with a `JobUnit`,
a `Records` and `Settings` bound to that transaction that acts as the job's principal only (another context is
`forbidden`, a dry run is refused). A handler reads settings there too and keeps no kernel of its own: a second
connection, taken while the job holds its records, could wait for ever (ADR 047). The module's writes (status change, draft report, alert messages in the outbox) commit with
the job's guarded completion or not at all, so a crash leaves nothing and a finished job never runs again. A timer
job whose module is off for the tenant, or that no handler of this runner takes, is deferred (attempt given back,
`automation.module_off` or `automation.no_handler`); switching the module on makes the deferred ones due at once.
A module plans further timer jobs as a write of its unit of work (`Write::Timer`: a declared kind of the
record's table, on a record the caller can see, keyed by instant); inside a timer job it commits with the job. The
derivation uses it to plan its next run at the instants as configured now. The server wires one runner (`AppState::runner`) for automations and the occurrence module's timers
(`OccurrenceTimers`); the in-process timer adapter is gone.

## Bulk commands (planning step 6)

`POST /v1/bulk/{entity}/{command}` with `{ "items": [ { "id", "inputs"?, "fields"? } ] }` plans one job of kind
`bulk` (`crates/kernel/src/bulk`) and answers it (202); `GET /v1/bulk/{entity}/jobs/{id}` answers its state,
`total`, `processed` and one result per item run so far (`ok`, or `refused` with the single command's code, params and
every refusal). Any declared command of any blueprint (module-only ones refused, as on the command route). The job
stores who sent it and runs as them: each item is the unit-of-work command write (`Records::batch` path) under a
savepoint, with every check the single command has and the sender's access as it is then; a refusal (422, 409,
404, 403) is that item's result, any other error rolls back the chunk and the lease core retries it. A run takes
`bulk.chunk_items` items, commits their writes, outbox rows, planned jobs and results with the guarded lease touch,
and is due again at once for the rest (`JobOutcome::Continued`, attempt given back), so each item runs exactly once.
`bulk.max_items` bounds a request (ceiling; 422 `bulk.item_count`). With `Idempotency-Key` the job key is
`bk/<actor>/<key>`: the same request answers the same job, another request under the key is
`command.replay_mismatch`. The status is the sender's only, under its entity, while they may view it; anyone else
gets 404. Bulk jobs have no pause or shadow (they are not flows). Findings: [lessons.d/bulk-commands.md](lessons.d/bulk-commands.md).

**Bulk update (G-PCW-40).** `POST /v1/bulk/{entity}/update`, for a table that declares no command of that name: each
item is `{ "id", "fields" }` with the record's `version`, and runs as that record's single update (`Write::Update`):
the same access, masks, locks, version check, rules and refusal codes, and an emptied optional text is no value. Refused
before a job, as the single update is: inputs (`field.wrong_type`), an entity whose update is module-only
(`record.module_only`), a field outside the edge's updatable fields (`field.not_updatable`). While the agency keeps a
text short (blueprint `shorten`, its rule on) a bulk update does not carry that field (422 `bulk.shortened_field`):
the item names no kind or mode, and the job row is kept. A replayed key compares the update flag too.

## Pause and shadow (ADR 008, GC3)

- `automations.paused` (type `flow_set`: declared automation ids, scopes platform and tenant): a paused flow's job
  is released to `held` when claimed (its due time kept, attempt given back), and is never claimed again until
  the flow is off the list; each round first makes held jobs of unpaused flows `pending` again (`RESUME`), so they
  run, late, once. The pause is read in the job's own transaction. A paused schedule keeps planning its firings:
  after a long pause each held firing runs once, late, and its condition decides on the record as it is then.
- `automations.shadow` (same type), or `mode: shadow` on the version: the run evaluates its stale check and
  condition, runs its actions with every check inside a savepoint that is rolled back, then writes a trail row
  `automation.<id>@v<n>.shadow` with what it would have done (`would`) and settles `done` with
  `automation.shadow`. No command, no outbox row, no job planned by the actions stays; a refusal is the live one
  (dead letter with its reason).
- `flow_set` keys are additive: the effective value is the platform value together with the tenant's, so a tenant
  can pause or shadow more flows, never lift the platform's. Unknown ids are refused (`config.unknown_flow`), and so is
  a flow declared `always_runs: true` (`config.flow_always_runs`): erasing personal data on time is one. Its runs read
  neither key, so a value stored before it was declared so stops nothing.

`GET /v1/settings/automations` says so of each live flow: `can_pause` is false for one whose live version is
`always_runs` (the console offers no pause for it), and `sends` is true when that version has a `notify` action (a flow
that sends nothing, a command only, is listed apart).

`GET /v1/config/modules` (whoever may view the settings; `locale` for the names) gives the console's Modules page the
pack's modules and each automation in its newest version, with what the platform and the agency each set in
`automations.paused` and `automations.shadow`, and the modules on by default (`enabled.pack`) and by the agency's own
choice (`enabled.tenant`, `null`: none). An automation's `module` is the one whose records it follows, `null` for records
no module can switch off; its `mode` is the pack's own.

## Running (`kernel::Automations`)

`run_once(tenant)` is one bounded round: plan schedules, claim up to `automations.batch` due jobs
(`FOR UPDATE SKIP LOCKED` through `LeasedTable`, attempts + 1, dead at claim past `automations.max_attempts`),
run each. `run_all()` gives every tenant one round per pass; `drain(tenant)` loops one tenant (test API). The
server's loop runs it (module timers included) with the outbox; `/test/timers/run` drains the tenant's due jobs.

Each job runs in **one transaction**, opened as its principal:

1. guarded lease touch (ours, `running`, not expired): no row back, nothing is done (`LostLease`). The touch also
   locks the job row until commit;
2. the record, read and locked under the principal's view rule (gone or invisible: `skipped`,
   `automation.record_gone`), the stale check, the condition;
3. the actions through the command door (`s_command`, `s_deliver`), as the principal, with its access residuals;
4. a trail row `automation.<id>@v<version>` on the record;
5. the guarded completion (`done`, `skipped` or `dead` with its reason), then commit.

A crash anywhere before the commit leaves nothing; the lease expires and the job runs again. A refusal (access,
state, validation) is a dead letter with its reason; an outage, or a refusal whose reason the registry declares `rerun_cures` (`write.contended`, `record.stale`: a re-run re-reads and recomputes), is retried with backoff
(`automations.retry_base_seconds` doubling to `automations.retry_max_seconds`) and dead with
`automation.attempts_exhausted` after the cap. Messages are outbox rows written in the job's transaction, keyed
by the job key, and sent after commit by the dispatcher.

**Clocks.** Lease times are the database's `now()`. Due times are compared with `Kernel::due_now`: the database
clock plus the tenant's test-clock shift (`clock - wall`, zero in production), so an instance whose own clock is
skewed does not run jobs early or late, and a test tenant's controlled clock still moves due dates (ADR 023).

**Time zones and DST** (`automations/time.rs`): the zone is the tenant's typed `tenant.time_zone` (an unparseable
one is an error, never UTC). A wall-clock time in a DST gap becomes the first valid minute after it; one that
occurs twice fires once, at the earlier instant. `days` offsets keep the local time (a day across a change is 23 or
25 hours); `minutes` are exact.

## Config keys and reason codes

`automations.batch`, `.lease_seconds`, `.max_attempts`, `.retry_base_seconds`, `.retry_max_seconds`,
`.max_chain_depth`, `.fanout_page`, `.fanout_max`, `.paused`, `.shadow` (packs/core/config-registry.yaml; every int key declares `min`
and `max`, and `ceiling: true` makes the platform value an upper limit for pack and tenant values). Reasons: `automation.attempts_exhausted`,
`.run_failed`, `.condition_false`, `.condition_error`, `.stale`, `.record_gone`, `.chain_too_deep`,
`.spec_invalid`, `.fanout_capped`, `.paused`, `.shadow`, `.no_handler`, `.module_off` (packs/core/reasons.yaml); refusals of the actions keep their own codes (`access.forbidden`,
`lifecycle.transition_not_allowed`, ...).

## Tests

`crates/kernel/src/tests/automations.rs` (database), `automations/time.rs` and `automations/mod.rs` (unit),
`crates/kernel/tests/automations_fitness.rs` (no pack names or numeric limits in the automation code), manifest
tests for validation and the lock. Every protection has a mutation in `tests/mutations.d/kernel-automations.yaml` (`scripts/mutate.sh`).

## Open points

- Tenants cannot publish their own automation versions yet: versions come with the pack (deploy = publish).
- A pause holds a job from the moment its run transaction reads the setting; a run already past that point
  completes.
- Module timer jobs have no pause or shadow (they are not flows); jobs of records written before this change were
  planned in memory and are not migrated (no production data yet).
