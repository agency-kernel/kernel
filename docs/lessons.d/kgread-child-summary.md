# Findings: kgread/child-summary

Same columns as [lessons.md](../lessons.md). A guardian reads each child as a summary (G41).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-child-summary-1 | A read widened to summary-only rows also widens every path that reads through the record read: a record's history (it tells other fields), read-model counts and ages, list labels and lookups (they read other columns) | Summary-only rows: every column outside `access.summary` is masked to the rows the reader may `view` (labels, internal fields, counts, ages and lookups included); a list filter, sort, search or group outside the summary is `list.summary_only` before any read; history needs `view` (`read_in_full`) | `people.rs` `a_guardian_reads_each_child_as_a_summary`; mutations `kgread-summary-masks`, `kgread-summary-counts`, `kgread-summary-terms`, `kgread-summary-children-only`, `kgread-summary-no-history`, `kgread-summary-learners-only` | 004 | enforced |
| kgread-child-summary-2 | A computed column is stored by the database, so a summary that names one would show whatever it reads, masked or not (an age would tell a birth date) | A computed column in `access.summary` reads summary columns only, refused at load otherwise | `manifest` `a_summary_reads_summary_columns_only`; mutation `kgread-summary-computed-reads` | 004 | enforced |
