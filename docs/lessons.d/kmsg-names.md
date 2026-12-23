# Findings: kmsg/message-values

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 5 (f-messages-session), part 1.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-names-1 | A name copied into the outbox outlives the person's correction or erasure | A name is read when the message is sent and when the inbox shows it, and is never stored with the delivery | kernel names_are_read_when_sent_and_never_stored; mutation kmsg-names-inbox-now | 010 | enforced |
| kmsg-names-2 | A first version named people to whoever could view the record, wider than the screen | A message names a person only where the record's own label names them to that reader: one read serves the screen and the message, no second rule | kernel a_message_names_only_whom_its_readers_screen_names; mutation kmsg-names-label-rule | 004, 010 | enforced |
| kmsg-names-3 | A person not named left a gap in the sentence | Someone not named is said with the pack's word, in the reader's language | the same test; mutation kmsg-names-word-for-unknown | 010 | enforced |
| kmsg-names-4 | A step could put any label in a person's place | A step's name is a label that holds a person's display, checked at load | manifest names_in_a_step_are_checked_at_load; mutation kmsg-names-person-only | 010 | enforced |
