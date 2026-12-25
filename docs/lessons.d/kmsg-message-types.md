# Findings: kmsg/message-types

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 3 (f-message-texts), the standard texts.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-types-1 | A message text is first read by the person who gets it, so a forgotten value shows as `{name}` to a family | Every declared message renders with sample data in every language of the pack, with nothing left to fill and no variable unused | manifest `message_texts_render` every_message_renders_with_sample_data_in_every_language, a_missing_variable_is_found; mutation kmsg-types-unfinished | 023 | enforced |
| kmsg-types-2 | An invitation or a sign-in code an agency switches off locks people out, and nobody sees why | Messages under `message.account.` and `message.invitation.` are `required` | manifest `message_texts_render` sign_in_and_invitation_messages_are_required; mutation kmsg-types-required | 029 | enforced |
