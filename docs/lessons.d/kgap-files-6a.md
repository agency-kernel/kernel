# Findings: kgap/files-6a

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file upload over HTTP, ADR 031 decision 5).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-6-1 | A file a browser opens in place could run script in the platform's origin, and a display name put in a header could break it | A download is `Content-Disposition: attachment` (the name percent-encoded per RFC 8187, an ASCII fallback), `nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`, `Cache-Control: private, no-store`; upload and delete are the record's edit, download its view (the kernel's file port) | tests/files.rs (access per role, the headers); files::tests (the name cannot break the header); mutations kgap-files-attachment, -nosniff, -csp | 031 | enforced |
