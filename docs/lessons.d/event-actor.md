# Findings: feat/event-actor

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Planning F18 (`docs/planning-module.md` §6.1 T12: the family message on a provider cancel, none on a staff
cancel). Mutations are entries of `tests/mutations.d/kernel-automations.yaml` (`scripts/mutate.sh --only <id>`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ea-1 | An automation condition saw the record and the event kind, not who made the write, so a pack could not tell a provider's cancel from a staff one without module code | A record event (created, changed, state entered, command run) carries the write's actor, captured when the job is planned in the write's transaction; conditions read it as `event.actor`. A time event has none. Nothing in the kernel names a role or a field: the pack compares it (`event.actor == record.provider_id`) | `family_told_of_a_provider_cancel_not_of_a_staff_cancel` (asserts the provider cancel sends the family SMS before asserting the staff cancel does not); mutation `event-actor` | — | enforced |
| ea-2 | Changing what a live automation sends needs a new version, not an edit: `session_cancelled` v1 told the family of every cancel | `session_cancelled` v2 tells the pupil and the tutor; `session_cancelled_family` v1 tells the family (SMS, guardian fallback) on a provider cancel only. The automations lock pins both; v1 stays for jobs already planned | `automations_resolve_in_the_pack` (9 live), `flow_steps_and_template_variants`, kernel automation tests pinned on `session_cancelled@v2` | — | enforced |
| ea-3 | Left: automation conditions are parsed at load, not type-checked (C10), so a time-trigger condition reading `event.actor` loads and dead-letters at run time with `automation.condition_error` (loud, never a silent false). `event.actor` is the acting party, not the subject a staff member acts for | — | — | — | open |
