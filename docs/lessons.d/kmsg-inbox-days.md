# Findings: kmsg/inbox-days (the inbox by day, older messages, the badge's highest number)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| minbox-1 | The inbox stopped at its first page and only said that older messages exist; a list a reader has grown would go back to its first page at each refresh | Older rows are read from the last one shown, by its time and id together, under the same walls; a new read keeps what stands below it | `the_older_messages_follow_the_last_one_shown`, `inbox-days.test.ts`; mutations `inbox-older-*` | 004 | enforced |
| minbox-2 | "99+" was written in the client | The highest count a badge writes out is the agency's (`messaging.inbox_badge_max`), and the bell, the navigation and the block all read it from the server | `each_agency_keeps_messages_for_its_own_time`, `inbox-days.test.ts`; mutations `inbox-badge-*` | 011 | enforced |
| minbox-3 | "Today" depends on whose clock says it | A message's day is that of the zone its time is shown in | `inbox-days.test.ts`; mutations `inbox-day-*` | - | enforced |
