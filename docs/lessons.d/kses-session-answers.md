# Findings: kses/session-answers (who came to a session, and the absence answer)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| attendance-lock-1 | The roster closed with a cancelled session, but the attendance on that roster stayed open | What a record vouches for closes with it: a lock on one table of a session is asked of the others that say who took part | `attendance_rules::a_cancelled_session_takes_no_attendance`; mutation `attendance-lock-cancelled` | - | enforced |
| attendance-lock-2 | Who came could change behind a report staff had validated. A lock that read the report itself, with the writer's rights, refused staff who may not see it every change of the roster | A lock asks about a record its writer may not see through a state its parent carries (`report_review`), never through the hidden record | `reports::a_session_is_closed_while_its_whole_report_is_validated`; `reports::a_remote_session_is_not_settled_by_its_report`; mutations `attendance-lock-closed`, `attendance-lock-remote` | - | enforced |
| attendance-lock-3 | A session with no section to validate closes with its tutor's signature, which is never taken back: a lock on "closed" froze who came for good | A lock on what someone vouched for names who did, and only holds where they can take it back | `reports::a_session_is_closed_while_its_whole_report_is_validated`, `reports::sessions_validated_before_are_marked_so`; mutations `attendance-lock-signed`, `attendance-lock-migration` | - | enforced |
| absj-withdraw-1 | Staff could open a session's absence answer again but not close it: a permission given by mistake stayed open until the tutor used it | A command that opens something for someone else has its counterpart, for the same people and with the same guards, refused when nothing is open | `absence::staff_take_back_the_permission_to_answer_again`; mutations `rejustify-withdraw-*` | - | enforced |
