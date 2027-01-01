# Findings: kses/event-lists

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Tests in `crates/server/tests/planning_server.rs` and `event_guests.rs`; mutations in `tests/mutations.d/kses.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| evl-1 | The list of event summaries named neither the school nor the activity | A summary holds its event's activity, kept in step by the event's own cascade as a principal of its own: whoever changes the event may have no right on the summary | `a_summary_names_its_events_school_and_activity` | 004 | enforced; a summary opened before this reads no activity until its event's changes |
| evl-2 | Pupils without an account who came to an event were counted nowhere | `guest_count` counts an event's guests, erased ones too, under the reader's own view: who may not read them counts none | `an_event_counts_its_guests_for_its_staff_only` | 048 | enforced |
| evl-3 | Events are planned for school levels, and nobody could list those of one level | What a session is planned for is a filter of its list, whether it holds one value or several | `sessions_are_filtered_by_level`; mutation `session-level-filter` | - | enforced |
