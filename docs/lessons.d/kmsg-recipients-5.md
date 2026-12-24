# Findings: kmsg/recipients-5

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 2 (k-notify-recipients), part 5 of 5.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-notify-recipients-7 | A reply address stored with the message would outlive an opt-out or a departure | The reply address is read when the message is sent, from a person who may still view its record and has not opted out; never from an internal field | kernel `tests::notify_recipients` replies_go_to_nobody_who_opted_out_or_left, manifest replies_never_go_to_an_internal_person; mutations kmsg-reply-to-who-left, -reply-to-internal | 004, 006 | enforced |
