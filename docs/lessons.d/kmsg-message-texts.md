# Findings: kmsg/message-texts

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 3 (f-message-texts), an agency's own words.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-texts-1 | A text with a placeholder nobody fills would reach families as "{name}" | An agency's text is checked when it is set, a draft included, against what the pack declares | kernel `tests::message_texts` a_text_that_could_not_be_sent_is_refused, each_agency_sends_its_own_words; mutations kmsg-texts-variable, -brace, -length, -blank, -declared, -settings | 029 | enforced |
| kmsg-texts-2 | Falling back to an agency's English text would turn its French messages English | The agency's text wins within a language, never over the pack's text in the reader's language | kernel `messaging::texts` the_reader_keeps_their_language; mutation kmsg-texts-language | 029 | enforced |
| kmsg-texts-3 | Rendering escaped the values only, as the text was the pack's | An agency's text is escaped for its channel like the values | kernel `messaging::texts` an_agencys_text_is_words_never_markup; mutation kmsg-texts-markup | 010 | enforced |
| kmsg-texts-9 | The agency's text was filled before the instants were turned into its wall time, so it showed raw UTC beside a pack text that did not | Every text of a message is filled from the same values, after its instants are written in the agency's zone | kernel `tests::messaging` timer_replay_sends_nothing_new; mutation kmsg-texts-wall-time | 010 | enforced |
| kmsg-texts-10 | A sign-up code goes out beside the outbox, so an agency's words for it would have been ignored, and words without the code would lock people out | A message sent outside the outbox reads the agency's words too; a template declares the variables no text of it may leave out (`shows`) | kernel `tests::codes` a_code_is_sent_in_the_agencys_own_words, `tests::message_texts` a_text_that_could_not_be_sent_is_refused; manifest untyped_or_mismatched_template_variables_are_refused; mutations kmsg-texts-code-own, -code-shown | 010 | enforced |
