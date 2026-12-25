# Findings: kgap/files-9

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file fields in the native client: upload and
download, ADR 031).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-9-1 | The native file field needs device effects (a picker, a file in the cache, the share sheet), but the e2e harness runs native as a browser build, where those modules do not run. Importing `files-io.ts` with its extension made the browser build bundle the device module, and the build failed. | A native module with device effects has a `.web.ts` twin, and its callers import it without an extension, so each build picks its own; the logic both use (here the cache file name) lives in a plain module with a unit test. | `test/e2e/file-field.spec.ts` native cases (download, replace, remove, a reader without the right, a failure said); `test/unit/files.test.ts` cacheName | 031 | enforced |
