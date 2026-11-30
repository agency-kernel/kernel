# Findings: feat/series-generic-edge

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Demo lane A1, U5. Test in `crates/server/tests/planning_server.rs`; mutations in
`tests/mutations.d/planning-server.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| a1-2 | The planning UI could not list or show series: they were served by the occurrences module's own routes only, which the generic records screens do not read | Series are on the generic records edge for reads and their metadata (list with search, filters and sort, detail, row flags); creates and plain updates stay the module's routes, which generate and re-key occurrences, so the edge refuses both (`record.module_only`) | `series_are_read_on_the_records_edge_and_written_by_the_module` (site scope, hidden and unknown alike, edge writes refused); mutations `series-generic-edge`, `series-edge-create-module-only` | 012 | enforced (tier 1) |
