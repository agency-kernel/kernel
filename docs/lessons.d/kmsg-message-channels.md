# Findings: kmsg/message-channels (factory of messages, first piece)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mchan-1 | An email beside a message in the app took an automation, a template and two texts each time | A step names all its channels, and an agency changes each one for itself | `an_agency_sends_a_message_on_several_channels`, `the_packs_own_channels_are_changed_one_by_one`; mutations `kmsg-channels-each`, `kmsg-channels-also` | 008 | enforced |
| mchan-2 | An empty list for one channel left another automation that sends the same message on none, without a word | A setting that would silence a message says so when it is set; switching off is `messaging.off` alone | `the_packs_own_channels_are_changed_one_by_one`; `a_choice_the_pack_outgrew_silences_nothing`; mutations `kmsg-channels-never-none`, `kmsg-channels-outgrown` | 008 | enforced |
