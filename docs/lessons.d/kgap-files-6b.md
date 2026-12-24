# Findings: kgap/files-6b

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file upload over HTTP, ADR 031 decision 3).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-6b-1 | The edge reads every body up to `edge.body_max_bytes` (1 MiB by default) before any route runs, so the file route alone cannot take a larger body | The edge gives the upload route (PUT `/v1/files/{entity}/{id}/{field}`) the caller's `files.max_bytes` as its body limit, the declared length refused before the body is read (413 `edge.body_too_large` with `max`); every other body keeps the JSON limit | tests/files.rs::an_upload_takes_the_files_limit_not_the_json_one (an upload over the JSON limit stored, a PATCH over it refused, an upload over the files limit refused, a declared length answered while the body is never sent); mutation kgap-files-upload-limit | 031 | enforced |
