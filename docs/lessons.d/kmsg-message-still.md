# Findings: kmsg/message-still (what must still be true when a message is sent)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mstill-1 | A message held until the morning, or tried again, only looked at its own record: a tutor who handed the report in at night was asked for it in the morning | What a message needs of other rows is said on its step (`still`) and asked again just before it leaves | `a_message_is_dropped_once_its_person_has_arrived`, `a_message_waits_for_the_row_it_needs`, `who_arrives_while_the_message_waits_for_its_turn_is_not_told`, `a_report_handed_in_overnight_is_not_asked_for_in_the_morning`, `a_report_written_the_same_night_is_not_asked_for`; mutations `kmsg-still-*` | 008 | enforced |
| mstill-2 | A message that comes, or does not, tells what the row it looks at holds | `still` reads no internal field, and only by an index, since it is asked for every message | `a_message_depends_only_on_rows_it_may_tell_of`; mutations `kmsg-still-internal`, `kmsg-still-index` | 004 | enforced |
