# Findings: kses/pair-scopes (k-pair-lifecycle, part 2: which pairs a coordinator reads)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| scope-1 | A setting that narrows a role, written as a `forbid`, would also narrow a manager who holds that role too | A setting that takes away narrows the one permit it is about, never a `forbid`, and is the presence of a word the pack gives, so a list that was not read leaves less, not more | `a_coordinator_reads_the_pairs_the_agency_leaves_them`; mutations `pair-scopes-*` | 004 | enforced |
| scope-2 | An entry of a list of ids that is no id is skipped by the reader, and what it was to hide stays open | A setting that hides by id refuses an entry of another shape when it is set (`format`, on lists too), and one for a role whose policies do not read it (`allowed`) | `a_list_key_holds_only_entries_of_its_format`; mutations `hidden-types-format`, `hidden-types-role` | 004 | enforced |
| scope-3 | (review) With only their own pairs to read, a coordinator was offered to hand one over and always refused: the pair would leave their reach | The flag of a command that gives a record to somebody else asks the right to edit as it stands once it is given | `a_coordinator_reads_the_pairs_the_agency_leaves_them`; mutation `pair-scopes-handover-flag` | 004 | enforced |
