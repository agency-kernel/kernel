# Findings: kppl/read-scopes

Same columns as [lessons.md](../lessons.md). How far each role reads people (k-read-scopes).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| read-scopes-1 | A second filter beside the policies would have to be repeated on every path that reads people | A setting that widens or narrows reading is a fact the policies read (`Role::"x".reads`), never a filter of its own | `crates/server/tests/read_scopes.rs` compares the list, its total, the count, the export, the record and its history; `tests/mutations.d/kppl-scopes.yaml` | 004 | enforced |
| read-scopes-2 | Reading more people would have opened their special-needs answers, and let a coordinator write them | A record only listed roles read follows the pack's own scopes, not those an agency adds | `beyond_the_site_is_the_record_alone`; mutation `kppl-scopes-answers` | 004 | enforced |
| read-scopes-3 | A person's reach now also comes from a field on someone else's record (who follows whom), which no reach check looked at | A field that lets its person read a record counts as that person's reach | `who_follows_someone_elsewhere_is_out_of_a_sites_reach`; mutation `kppl-scopes-follows-reach` | 004 | enforced |
| read-scopes-4 | Reading a pair was enough to plan a session or a series on it, which was harmless only while whoever read one could change it | Where a role comes to read a record it may not change, every reference to that record that changes it asks for `edit` (`ref_edit`) | `managed_reaches_the_pairs_someone_follows`; mutations `kppl-scopes-pairs-no-session`, `-no-series` | 004 | enforced |
