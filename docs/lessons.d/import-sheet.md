# Findings: kppl/import-sheet

Same columns as [lessons.md](../lessons.md). Import of people from Excel or CSV (k-import-sheet).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| import-sheet-1 | A preview judged in the page would drift from the server's answer | A preview is the import's own job, each run undone before its results are stored; what a row would answer is never worked out twice | `crates/server/tests/import.rs`; mutation `kppl-import-preview-undone` | — | enforced |
| import-sheet-2 | "This person is already there" tells that a person exists | The duplicate rule tells of a record only when the importer sees it, compared fields included; otherwise the row is judged as if there were none | `a_duplicate_is_what_the_agency_says_it_is`; mutation `kppl-import-hidden` | 004 | enforced |
| import-sheet-3 | `?dryrun=true`, ignored, would have written the file its sender meant to try | The bulk route refuses a query parameter it does not read | `the_agency_sets_the_columns_and_lowers_the_limit`; mutation `kppl-import-misspelt` | — | enforced |
| import-sheet-4 | An `.xlsx` is a zip: a small file can unpack to gigabytes in the page | The reader stops at 50 MB, counted as it reads, never from the sizes the file claims, and with the empty cells a far column stands for | `spikes/s4-ui/test/unit/import.test.ts`; mutation `kppl-import-far-cells` | — | enforced |
| import-sheet-5 | Two files chosen one after the other: the first, slower to read, came last and its people were offered for import | What is read late is shown only when nothing was chosen since, and choosing takes away the rows shown before | `spikes/s4-ui/test/e2e/import.spec.ts`; mutation `kppl-import-late-file` | — | enforced |
