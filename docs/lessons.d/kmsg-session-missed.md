# Findings: kmsg/session-missed

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 5 (f-messages-session), part 3.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-missed-1 | One "missed" message would tell a family that their tutor was asked to explain | Each kind of absence has its own message and its own people: the pupil's side, the tutor alone, or all of them | kernel each_kind_of_absence_tells_exactly_its_people; mutation kmsg-missed-tutor-only | 008 | enforced |
| kmsg-missed-2 | An agency with no help address would send "Help:" and nothing | A message showing a setting that is empty is not sent and says which one | kernel a_message_with_an_empty_setting_is_not_sent; mutation kmsg-setting-empty | 010 | enforced |
| kmsg-missed-3 | A free text setting shown in messages could hold line breaks or hidden characters | A setting people read in a message is a `text` key with a format that holds one plain line, from a closed list | manifest names_in_a_step_are_checked_at_load; mutations kmsg-setting-format, kmsg-setting-plain | 011 | enforced |
| kmsg-missed-4 | A tutor or the office can confirm or correct who was absent after the first message went out | The same answer tells nobody again; another one tells the people it concerns | kernel a_corrected_absence_is_told_and_a_confirmed_one_is_not; mutation kmsg-missed-told-once | 008 | enforced |
| kmsg-missed-5 | Two lanes each added a setting for the agency's help page; one left empty would have stopped messages without a word | Before adding a setting, search main and the open branches for one that says the same thing | review | 030 | enforced by review |
