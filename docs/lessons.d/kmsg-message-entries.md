# Findings: kmsg/message-entries (factory of messages, second piece)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ment-1 | One more message meant the same edit in six shared files, and two branches with one each always conflicted | A message is one file; it is written out as an automation, its templates and labels, and nothing else reads it | `a_message_in_one_file_is_the_rule_it_stands_for`, `a_copy_takes_what_its_words_use`, `a_message_file_says_what_is_wrong_with_it`; mutations `kmsg-entry-*` | 008 | enforced |
| ment-2 | A copy for staff could only be shipped to every agency or to none | A pack may offer a channel or a whole copy; it goes out once an agency asks | `an_offered_channel_waits_for_the_agency`; mutations `kmsg-offered-*` | 008 | enforced |
| ment-3 | An email to a pupil who has guardians goes to the pupil's own address, not to the guardians | A file of `messaging.d` cannot declare a contact channel that reaches someone beside their guardians: `family_of`. An agency can still move `in_app` to `email` for such a message (`messaging.channels`), as before | `a_message_file_says_what_is_wrong_with_it`; mutation `kmsg-entry-family` | 008 | enforced in `messaging.d` |
| ment-4 | A copy only offered, beside a message that is sent, could hide it: on the settings page the last step that shares a template won, and no test held that a rule with such a copy still runs the rest | A copy nobody asked for changes nothing for what stands beside it: not its line on the page, not its message, not its rule's commands | `a_copy_only_offered_hides_no_message`, `a_copy_nobody_asked_for_stops_nothing_else_of_its_rule`; mutations `kmsg-offered-page-*`, `kmsg-offered-beside-*` | 008 | enforced |
