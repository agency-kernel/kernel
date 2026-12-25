# Findings: kmsg/message-switch

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 3 (f-message-texts), the switch per message.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-off-1 | A switch read when a message is queued lets out what quiet hours still hold back | Whether an agency sends a message is judged when it is sent; what was off is not sent late | kernel `tests::message_switch` an_agency_switches_a_message_off_for_itself; mutations kmsg-off-at-send, kmsg-off-final | 006 | enforced |
| kmsg-off-2 | An agency could switch off the message that lets a person sign in | A template declared `required` is always sent, whatever value is stored; a pack whose sign-up code is not so does not load | kernel `tests::message_switch` a_required_message_is_always_sent, the_sign_up_code_is_always_sent, `tests::signup`; mutations kmsg-required-refused, kmsg-required-sent, kmsg-code-required, kmsg-code-required-at-load | 029 | enforced |
| kmsg-off-3 | A message the agency chose not to send would fill the list of failed ones | The list of failed messages leaves out what was switched off | kernel `tests::message_switch` an_agency_switches_a_message_off_for_itself; mutation kmsg-off-not-failed | 023 | enforced |
| kmsg-off-4 | A misspelt key in the switch would read as done and switch nothing off | The switch refuses a message the pack does not declare | kernel `tests::message_switch` an_agency_switches_a_message_off_for_itself; mutation kmsg-off-unknown | 029 | enforced |
