# Findings: feat/i18n-locales

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| i18n-1 | The manifest read only `i18n/en.yaml` and `/v1/meta` answered every reader in English, while a demo agency works in French (G5) | A pack (or `core/`) may add `i18n/<lang>.yaml`, named by a BCP-47 tag; any other file there is refused. English stays the reference: a translated key must have an English label and the same `{placeholders}`, and a key a language lacks reads English (`Manifest::label_in`: exact tag, then primary language, then English). `/v1/meta/{entity}?locale=` answers its labels and refusal texts in that language; no locale or an unknown one reads English. Nothing else in the answer depends on the locale | units `i18n::tests::*` (en + fr, missing key, unknown locale, unknown file, key and placeholder checks, tags); `meta_locale.rs` `meta_answers_in_the_readers_language_and_falls_back_to_english`; mutations `i18n-file-names-checked`, `i18n-translations-checked`, `i18n-placeholders-kept`, `i18n-english-fallback`, `i18n-meta-reads-locale` | 012 | enforced |
