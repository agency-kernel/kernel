# Findings: kresp/k-bulk-picker-r2

Same columns as [lessons.md](../lessons.md). Lane K-RESP, a follow-up of G-PCW-50 (kgap/bulk-picker landed the row).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-bulk-picker-r2-1 | A bulk action asks one value for every picked row, but a reference's list could depend on a field of each row (the cancel reason, by each session's delivery mode): the bulk cancel with a reason compiled and its picker stayed disabled at run time. A list of references was asked as one; the picker's query was not checked for search or for the target's display; Enter in the search box sent the action with the earlier pick. | An asked reference is a single one, and its source depends only on fields the command fixes or on the caller's roles (`$roles`; then the server serves one list); the picker's query searches its list and serves id and the target's display, as a form's picker; Enter in a picker searches, never submits. | `test/unit/bulk-picker-rows.test.ts`, `test/e2e/bulk-action-form.spec.ts` "Enter in a bulk picker"; mutations `kresp-bp2-*` | - | done |
