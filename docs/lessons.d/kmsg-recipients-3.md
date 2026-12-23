# Findings: kmsg/recipients-3

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 2 (k-notify-recipients), part 3 of 5.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-notify-recipients-5 | A step sent to whoever a field named, even someone who could no longer open the record | Whoever an automation's message reaches must be able to view its record when it is sent, under their own access; a guardian is judged on theirs | kernel `tests::notify_recipients` a_message_reaches_only_those_who_may_see_its_record_when_it_is_sent, the_shipped_steps_reach_people_who_may_see_their_records; mutations kmsg-view-at-send, -view-reached-person | 004, 006 | enforced |
| kmsg-notify-recipients-2 | The outbox key is per recipient, so a guardian of two recipients got the message twice | One message per person reached: checked under the person's lock right before the send; a row waits while its twin is on its way | a_guardian_of_two_participants_gets_one_message, a_message_waits_while_the_same_one_is_on_its_way; mutations kmsg-same-message-once, -same-message-on-its-way | 006 | enforced |
| kmsg-notify-recipients-6 | A person was told of what they had just done | `except_actor` leaves the actor out when the message is queued; refused at load where the actor is unknown or could be reached through a fallback | the_actor_is_left_out_and_an_opt_out_wins; mutations kmsg-actor-left-out, -actor-guardian-fallback | 006 | enforced |
| kmsg-notify-recipients-3 | One set read up to the cap looks as if it fits | A set is read one past the cap, so a large one is refused, not cut | one_set_over_the_cap_reaches_nobody; mutation kmsg-recipients-set-not-cut | 024 | enforced |
| kmsg-notify-recipients-4 | The rule on internal fields was proven for one set only | Each field a set reads is checked, whichever set names it | manifest `no_set_of_recipients_reads_an_internal_field`; mutations kmsg-related-party-internal, kmsg-through-field-internal | 004 | enforced |
