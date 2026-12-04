# Findings: kd3/message-locale

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane KD3, G32 (inbox kd3 #31). Tests `captured_messages_read_as_their_text_in_a_locale` (server, commands) and
`a_captured_message_reads_its_variant_text_or_its_key` (server, testapi); mutations in
`tests/mutations.d/kd3-message-locale.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kd3-12 | The demo's message page showed a captured message as its template key and raw values, so nobody could see what a French family actually reads; no recipient locale is stored anywhere (people, contact points) | `/test/messages?locale=` returns each message's `text_key` (its variant's text key) and `text`: that text in the locale asked for (a key the language lacks, or an unknown locale, reads English: `label_in`), its values filled as a plain-text channel would (`messaging::render`), or the template key when the pack has no text for it. The demo page asks with `--locale` (French by default) and shows the text over the key. A stored per-person locale is post-demo backlog (kd3 #31) | `captured_messages_read_as_their_text_in_a_locale` (the family's guardian variant and the pupil's default variant in French; English without a locale or with one the pack lacks), `a_captured_message_reads_its_variant_text_or_its_key`; mutations `captured-text-in-locale`, `captured-text-of-its-variant`, `captured-text-falls-back-to-the-key` | 010, 023 | enforced (tier 2) |
