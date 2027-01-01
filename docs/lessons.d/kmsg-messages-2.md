# Findings: kmsg/messages-2 (factory of messages, second batch)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mbatch-1 | Whoever booked a meeting had the last reminder in the app only, where nobody without an account yet looks | A reminder shortly before a meeting goes by email too, to whoever still holds the booking | `a_booked_meeting_is_reminded_twice`; mutations `meeting-hour-email-*` | 008 | enforced |
| mbatch-2 | Only a session's tutor was reminded of a report at a school, while volunteers write it with them | The volunteers on the roster are reminded too, without the pupil's name, until anybody hands a section in | `volunteers_are_reminded_of_a_report_at_a_school`; mutations `report-volunteers-*` | 008 | enforced |
| mbatch-3 | Four of the five invitation emails had no test of their own: a kind that sent nothing would have been seen by nobody | A message chosen by a value has a test that sends every value | `each_kind_of_invitation_has_its_own_email`; mutation `invitation-on-site-email` | 008 | enforced |
