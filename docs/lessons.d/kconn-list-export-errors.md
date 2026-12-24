| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kconn-list-export-errors-1 | The list page saved whatever the export answered, so staff downloaded a .csv holding a refusal | A page that saves an answer as a file checks the status first, and shows the refusal where the button is | `export-refused.spec.ts`, mutation `list-export-refusal-shown` | 015 | enforced |
