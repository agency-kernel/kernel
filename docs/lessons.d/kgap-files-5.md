# Findings: kgap/files-5

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file upload, ADR 031 decision 3).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-5-1 | A tenant's total of file bytes is a read then a write: two puts at once both read the total before either writes, and both pass. A first concurrency test of two joined puts passed without the lock too (3 of 3 runs): the two units of work happened to run one after the other, so the test could not fail | A put takes a transaction-scoped per-tenant lock (`pg_advisory_xact_lock`), after the record's row lock (one order, no deadlock), then reads the tenant's stored bytes less the field's own file; past `files.tenant_max_bytes` it is refused `file.tenant_full` (409, `max`). A concurrency test forces the overlap it claims to test: a table lock lets both read and holds both writes until both wait | tests::files::a_tenants_files_stay_under_its_total (a put past the total, a replace counting only the new file, two puts held to overlap: exactly one passes); mutations kgap-files-tenant-total, kgap-files-tenant-lock (caught 3 of 3 runs) | 031 | enforced |
