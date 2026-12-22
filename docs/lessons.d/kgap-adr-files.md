# Findings: kgap/adr-files

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (f-people-kernel): file upload, step 1 of 3.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-adr-files-1 | A record could not hold a file: media were a URL or a pack asset, and the planned files service did not exist | A file is a field of its record, stored behind the `Files` port (Postgres `bytea` under RLS first), sniffed by content against declared types, limited by declared config, read only through the record's own view, never by a public URL | ADR 031; server tests and mutations come with the port and route PRs | 031 | planned |
