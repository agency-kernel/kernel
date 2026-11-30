# Findings: fix/i18n-lookup

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| i18n-2 | Review of #79 (G5): the locale fallback jumped from `zh-Hant-TW` straight to `zh`, skipping `zh-Hant`; `?locale=FR` read English though BCP-47 tags are case-insensitive; a malformed locale was looked up as is; the settings route's comment still said packs ship English only | A reader's locale is put in canonical case first (`manifest::i18n::canonical_tag`: lower-case language, title-case script, upper-case region) and a malformed one reads English; labels are then found by RFC 4647 lookup, dropping the last subtag until a language file has the key, then English. File names stay canonical. `/v1/settings` takes no locale yet and says so | units `i18n::tests::lookup_drops_one_subtag_at_a_time` (zh-Hant-TW), `a_locale_in_any_case_reads_its_language`, `an_unknown_locale_reads_english`; `meta_locale.rs` (`FR`, `fr-ca`); mutations `i18n-lookup-drops-one-subtag`, `i18n-locale-case-canonical`, `i18n-english-fallback` (search follows the new lookup) | 012 | enforced |
