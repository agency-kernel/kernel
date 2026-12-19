# Findings: uifix/import-list-values

Same columns as [lessons.md](../lessons.md). G-PCA-14: import@1 could not set a multi-select field.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-ilv-1 | G-PCA-1 gave records forms a list of options for a multi-select field, but import@1's `values` stayed bindings only and its CSV sent a multi-select cell as one string, so imported pupils had no mode and showed on no list | A value shape one block learns (a list for a multi-select field) is checked on every block that writes that field: import@1's fixed values take the list (validated as a form's: only a multi-select field, only its options), and a CSV cell of such a field is split into its choices, an unknown one reported at its row | `spikes/s4-ui/test/unit/import-list-values.test.ts`; `tests/mutations.d/ui-import-list-values.yaml` | - | enforced |
| uifix-ilv-2 | Review #142: the multi-select cell split on every comma, so an option whose label held one could only be named by its value; a cell of separators alone sent an empty list where an empty cell left the field out | A separator that may occur inside a name splits only where the piece names nothing whole; a cell that names nothing after splitting is treated as an empty cell | `spikes/s4-ui/test/unit/import-list-values.test.ts` ("#142 ..."); `tests/mutations.d/ui-import-list-values.yaml` (`-comma-label`, `-separators-only`) | - | enforced |
