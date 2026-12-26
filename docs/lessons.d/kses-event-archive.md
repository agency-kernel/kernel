# Findings: kses/event-archive (k-event-archive: a finished session can be put away)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| arch-1 | The state `archived` and who reads it were declared, but no command led there | A finished or cancelled session is archived by a user who may change it and still reads it afterwards (coordinators); anyone else is refused, and nobody changes it any more | `a_finished_session_is_archived_by_those_who_still_read_it`; mutations `archive-hides-the-session`, `archive-read-only` | 018 | enforced |
| arch-2 | A new final state was added after `cancelled`; the rules that freeze a cancelled session's report named that state alone, so archiving it opened the report again | Whatever a state freezes, the states reached from it freeze too: a report, its sections and scores, its reminders, the digest and the attendance test both | `a_cancelled_session_opens_no_report_and_freezes_an_open_one` (archived after); mutations `archive-freezes-section`, `-score`, `-report`, `-attendance`, `archive-no-reminder`, `archive-not-awaited` | 018 | enforced |
| arch-3 | Archiving one child of a joint session turned the joint session from done to missed: its state is read from its children under a view that hides archived ones | A joint session is archived before its children | `a_joint_session_is_archived_before_its_children`; mutation `archive-joint-first` | 018 | enforced |
