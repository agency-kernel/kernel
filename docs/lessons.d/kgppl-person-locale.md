# Findings: kgppl/person-locale

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane KG-PPL, x-locale-per-person (inbox kgppl #99). Tests `a_recipient_reads_messages_in_their_stored_language`
(server, commands) and `recipient_locale_is_checked_at_load` (manifest); mutations in
`tests/mutations.d/kgppl-person-locale.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgppl-pl-1 | No recipient language was stored anywhere (kd3-12): every message read the pack's default language unless the demo page's reader named one | A pack says where a Party's language is kept (`messaging.yaml` `recipient_locale: { entity, party, field }`, checked at load: a known entity, a uuid party field, a text field). The dispatcher reads it for the Party actually reached (a guardian's own language, not the pupil's), in the resolution's transaction, under no caller's view (a system read like the contact points): the first record in id order whose field holds a language tag, canonical (`canonical_tag`); none, an empty or a malformed value reads the default. It travels on `Message.locale`; a reader's `?locale=` still wins on `/test/messages` | `a_recipient_reads_messages_in_their_stored_language` (French for the guardian with no `?locale=`, a null row skipped, not the pupil's English; a malformed value reads the default; `?locale=en` wins), `recipient_locale_is_checked_at_load`; mutations `person-locale-read`, `-of-the-reached-party`, `-canonical`, `-reader-wins`, `-party-is-a-uuid` | 006, 010 | enforced (tier 1) |
