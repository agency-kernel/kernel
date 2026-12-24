# Findings: kgap/files-8

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file fields in the native client, ADR 031).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-8-1 | The native client has its own `display()`: a file value drew there as an empty string after the web one was fixed | A field type added to one client's `display()` is added to the other's in the same row, through the shared runtime helper (`fileText`) | test/e2e/file-field.spec.ts native case (red with native built without the branch, green with it) | 031 | enforced |
