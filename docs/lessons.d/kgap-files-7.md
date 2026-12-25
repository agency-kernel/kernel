# Findings: kgap/files-7

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file fields in the web client, ADR 031).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-7-1 | A file field's value is an object: the generic formatter drew it as an empty string, and the client had no way to send or fetch bytes with the caller's token (no public URL by design). New shell strings drew as their keys until their family was added to the compiler's `RUNTIME_FAMILIES` | A file value is shown by its name and size (`fileText`, shared by both clients). The records client puts, gets and deletes through the file route with the bearer token, every path part encoded. The web detail draws a download for any reader, and upload, replace and remove only when the row's `edit` flag says the caller may. A new `ctx.s` key family is added to `RUNTIME_FAMILIES` | test/unit/files.test.ts (the text, the routes with the token and the encoded parts); test/e2e/file-field.spec.ts (download saved under its name, upload, replace, remove, a reader sees the download only) | 031 | enforced |
