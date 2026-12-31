# Findings: ksrc/accents

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "lists".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-ac-1 | A search for "helene" did not find Hélène, and a name pasted with separate accents was found by neither spelling. | Words are looked for with every way to write their letters (`folded.rs`); a new search over people's words goes through it. | crates/server/tests/people.rs `a_search_reads_names_without_their_accents`; mutations `accents-in-the-text`, `accents-in-the-words` | 004 | enforced |
| ksrc-ac-3 | The letters were a list by hand: Ștefan, Nguyễn and İstanbul were not found, and an accent alone found everybody (review). | A list of what a standard defines is built from the standard and tested over its whole range; a text is checked for emptiness as it is compared, not as it is typed. | crates/kernel/src/folded.rs `every_accented_letter_is_read_as_its_plain_one`; crates/server/tests/people.rs `a_filter_reads_words_without_their_accents`; mutations `accents-of-every-letter`, `accent-alone-finds-nobody`, `accent-alone-is-too-short` | 004 | enforced |
| ksrc-ac-2 | The first version folded the stored text in the query. Every test passed, and a search over 40,000 names took 1.8 s instead of 0.06 s. | Widen what is looked for, not each row's text, and time a new search on a year of rows before review. | crates/kernel/src/folded.rs `pattern`; the timing by hand | 004 | documented |
