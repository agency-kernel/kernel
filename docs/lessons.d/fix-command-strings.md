# Findings: fix/command-strings

Same columns as [lessons.md](../lessons.md). Command labels the web renderer asks for at run time, found missing by
set-1 (feat/settings-page) and listed there as a known gap.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| cmd-1 | A list's create button without its own label (northwind-care and brightpath planning) and a form's submit fell back to "+" and "Submit": the renderer asks for `command.<id>` at run time, but the compiler shipped only fixed string families and resolved command labels at compile time for actions alone. Shipping the whole `command.*` family would have told every role the name of every command, including ones it may not run | A screen document carries the label of each command its pruned tree still names, and no other command's | `test/unit/command-strings.test.ts` (create button gets its label; for every tenant, role and page, labels shipped = commands named that have one), red on 3c55a86; `settings.test.ts` family check has no known gap left | 012 | enforced |
