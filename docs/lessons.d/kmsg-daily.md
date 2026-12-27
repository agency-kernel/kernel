# Findings: the daily report of each school (k-daily-school-report)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-daily-1 | A report made at a set hour needs the agency's own day: read in UTC, a late session falls on the next day and the hour moves with the clocks | The day, its bounds and the hour are the agency's local ones; it stays due until that day ends and for an hour at least (set at 23:59, the worker would mostly miss it), a day gone by is never made up for, and the unique index settles two runs at once | `one_for_each_school_with_a_session`, `a_day_with_no_session_makes_none`, `two_runs_at_once_open_one`, unit test `due_from_its_local_hour_on_its_days`; mutations `kmsg-daily-off`, `-hour`, `-day`, `-next-day`, `-called-off`, `-weekday`, `-late`, `-race`, `-module`, `-stops`, `-worker` | - | enforced |
| kmsg-daily-2 | Who is told was a list of roles fixed in the pack: an agency could not choose | A `staff` recipient set may name a setting (`roles_key`), read when the message is queued; loading refuses one that lists anything but roles | `the_staff_the_agency_lists_are_told_once`, `message_recipients_resolve_in_the_pack`; mutations `kmsg-daily-told`, `-key-both`, `-key-list` | - | enforced |
| kmsg-daily-3 | A report about a whole school copied from its sessions would show a reader what they may not see, and go stale | It copies nothing: it names the school and the day, and a screen lists the sessions under its reader's own rights; only staff of the school read and write it | `staff_of_the_school_complete_it`; mutations `kmsg-daily-scope`, `-first-writer`, `-by-hand` | 004 | enforced |
