# Findings: kmsg/load-checks

Same columns as [lessons.md](../lessons.md). Lane K-MSG, review remarks on row 2 (k-notify-recipients).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-load-1 | Eight refusals of a step whose recipients make no sense had tests but nothing showing the tests can fail | A step that names nobody, no org unit, an unknown role or a record that does not point to it is refused at load, each with its own mutation | manifest `message_recipients_resolve_in_the_pack`; mutations kmsg-load-timed, -by, -where, -org-unit, -no-role, -unknown-role, -both, -timer | 006 | enforced |
| kmsg-load-2 | Escaping an agency's text turned its line breaks into spaces, so an email of several paragraphs arrived as one | The agency's own line breaks are sent; one inside a value is not | kernel `an_agencys_text_is_words_never_markup`; mutation kmsg-texts-line-breaks | 004 | enforced |
| kmsg-load-3 | A sender name could hold characters nobody sees (soft hyphen, word joiner, byte order mark), though the format said it could not | `short_line` refuses every invisible character it names; each one is in the test | `each_agency_sends_on_its_own_channel_under_its_own_name`; mutation kmsg-sender-one-line | 004 | enforced |
