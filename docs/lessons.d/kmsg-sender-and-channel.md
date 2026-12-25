# Findings: kmsg/sender-and-channel

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 3 (f-message-texts), sender name and channel per agency.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-channel-1 | The outbox key names the channel, so a replay after an agency changed the channel would send the message again | A step's message to a person is queued once for an occurrence, whatever its channel | kernel `tests::message_channels` a_change_of_channel_never_sends_twice; mutation kmsg-channel-replay | 006 | enforced |
| kmsg-channel-2 | A channel the agency never declared would leave its messages dead in the outbox | A channel or template nobody declared is refused when it is set | kernel `tests::message_channels` each_agency_sends_on_its_own_channel_under_its_own_name; mutation kmsg-channel-declared | 029 | enforced |
| kmsg-sender-1 | A line break in a sender name adds a header to an email | A sender name is one line without control or invisible characters | kernel `tests::message_channels` each_agency_sends_on_its_own_channel_under_its_own_name; mutation kmsg-sender-one-line | 010 | enforced |
| kmsg-sender-2 | A step could name a setting declared `secret`; only another layer kept its value out of the message (rev1 NIT on session-missed) | A step that shows a secret setting is refused at load | manifest names_in_a_step_are_checked_at_load; mutation kmsg-setting-secret | 010 | enforced |
