# Findings: kgocc/event-summary

Same columns as [lessons.md](../lessons.md). A field event's summary (G46, RULE-SYN-001..003).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgocc-event-summary-1 | A summary is about one event; a tutor of another event, the family or another site's coordinator must not read or write it | Its own Cedar block (policies.d/event_summary.cedar): coordinators in scope, managers, the event's provider; anyone else reads it like an unknown id (deny by default); nobody creates one by hand (no `create` list, only the derived-status timer's create policy) | `planning_server.rs` `a_field_event_opens_its_summary_when_it_starts_and_keeps_its_first_writer`; mutations `event-summary-tutor-own`, `event-summary-coordinator-scope` | 004 | enforced |
| kgocc-event-summary-2 | The first writer and time are a record of who wrote the summary; a later edit or a generic write must not overwrite them, and an event that never started has no summary | The text is written through two commands only (no `update` list): `fill` sets text, `filled_by: actor`, `filled_at: now`; `rewrite` sets the text only; a blank text is `command.input_required`. Opened by `on_enter: in_progress` only, once per event (unique index, a second open is a no-op) | same test; mutations `event-summary-first-writer`, `event-summary-only-started` | 018 | enforced |
