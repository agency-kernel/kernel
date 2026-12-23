# Findings: kses/session-outcome-in-person

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Tests in `crates/server/tests/session_outcome.rs`; mutations in `tests/mutations.d/kses.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| sout-1 | An in-person session with its pupil marked present closed as missed: the derived rules read joins only, and nobody joins a room on site | An in-person outcome reads the recorded attendance, and a join only for a party nobody recorded; a remote one reads joins only; a field event is done by the clock | `an_in_person_tutorial_ends_as_its_attendance_says`, `an_in_person_meeting_is_held_when_someone_is_recorded_present`, `a_recorded_absence_wins_over_a_join`, `a_remote_session_keeps_the_outcome_of_its_room`, `a_field_event_is_done_by_the_clock` | 018 | enforced |
| sout-2 | Attendance is often entered after the end, when the state was final | A change of attendance derives the session again (`rederive` with `on_set`), and settled states may be corrected by the timer, a group with its child; never by an internal field | `attendance_recorded_after_the_end_corrects_the_outcome`, `a_group_follows_a_child_corrected_after_the_end`, `a_rederive_follows_only_visible_fields` | 004, 018 | enforced |
| sout-3 | Settling a session twice created its report twice: the unique index refused it, which aborts the Postgres transaction, so the new state was lost though the code treated the duplicate as a no-op | Inside a unit of work, look before creating; never catch a unique violation and go on without a savepoint | `attendance_recorded_after_the_end_corrects_the_outcome` | 008 | enforced for reports; `event_summaries` has the same catch, reached once per event today |
| sout-4 | Left: a report drafted for a session later corrected to missed stays as a draft; sessions settled before this change are not derived again until their attendance changes | A clean-up of both needs a decision | none | 018 | open |
