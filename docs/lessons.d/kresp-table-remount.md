# Findings: kresp/table-remount

Same columns as [lessons.md](../lessons.md). Lane K-RESP, NIT 3 of rev8's review of f-bo-list-tools (#57).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-table-remount-1 | A kept list (`remember: session`) was keyed per record but read its kept state once, on mount: going from one record to another on the same page kept the last record's search on screen and wrote it over the other record's kept state. Review (rev8) found the first fix threw the list away while the page read the same record again (its arguments missing for a moment: focus, open details and typed letters lost), and left the sort, which lives in page state, going from one record to the other | State read once from a key is read again when the key changes: a kept list is mounted anew per key (`key={rememberKey(...)}`), so each record's list starts from what was kept for it, its sort included (page state set to that record's sort, or none). The key holds while the arguments are missing (the same record read again), and nothing is kept under the bare list id | e2e table-remount (another record, the same record read again, the sort); mutations kresp-table-remount-* | - | enforced |
