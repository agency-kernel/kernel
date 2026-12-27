# Findings: kconn/sms-cap

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| sms-cap-1 | A spending limit checked before the transaction that spends lets two workers pass it together; read once per batch, it lets the rest of the batch pass a limit lowered meanwhile | A limit on money is read and counted under a lock, in the transaction that lets the spending happen | `the_month_is_counted_under_its_lock`, `a_batch_meets_the_limit_and_the_month_of_each_message`; mutations `sms-month-lock`, `sms-month-limit` | 010 | enforced |
| sms-cap-2 | Counting only what is known to be sent misses the messages whose answer was lost, which are paid all the same | A limit counts what may have been spent, and nothing that cannot have been: one test row per case | `the_month_counts_what_may_have_been_paid`; mutations `sms-month-count-*` | 010 | enforced |
| sms-cap-3 | Sign-up codes leave outside the outbox, and passed a limit that counted the outbox | A limit on a paid channel is asked at every place that calls its adapter | `a_code_by_sms_counts_in_the_agencys_month`; mutations `sms-month-codes`, `sms-month-codes-count` | 010 | enforced |
| sms-cap-4 | The month was the agency's own, and a change of its time zone opened a second one | Who a limit holds cannot move its period | `a_change_of_time_zone_opens_no_new_month` | 010 | enforced |
| sms-cap-5 | "An agency may only lower the platform's number" was one line of configuration that no test held: without it an agency set its own month (rev6) | A limit on money has a test with the platform's number below the one the agency saved | `an_agencys_month_is_never_above_the_platforms`, `an_agencys_sms_is_never_longer_than_the_platforms`; mutations `sms-month-ceiling`, `sms-text-ceiling` | 010 | enforced |
