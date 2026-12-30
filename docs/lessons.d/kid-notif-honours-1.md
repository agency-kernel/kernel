# Findings: kid/notif-honours-1 (f-support-notifs part 1a, G35: a message step honours the recipient's own choice)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kid-nh-1 | A member's notification settings (G35) had been stored for weeks, and every reminder still went to everyone: nothing read them, and no test asked whether a setting changed what is sent | A setting a person can change is wired to what it governs, with a test that the effect follows (here: off leaves them out, no row takes the field's default); the declaration names the settings record, the kernel never knows its entity | `a_person_who_turned_a_message_off_is_left_out`, `a_choice_off_by_default_tells_only_who_turned_it_on`, `a_step_honouring_a_choice_is_checked`; mutations `kid-notif-honours-applied`, `-default` | messaging.md | done |
| kid-nh-3 | First-pass review: the refusal of `honours` on a blueprint timer's step had no case, and a mutation removing it survived; the timer path never reads the choice, so it would have loaded and been ignored | Every load refusal of a new key gets its own case in that key's refusal test, and a mutation | `a_step_honouring_a_choice_is_checked` ("HONOURS ON A TIMER'S STEP IS REFUSED"); mutation `kid-notif-honours-not-on-a-timer` | messaging.md | done |
