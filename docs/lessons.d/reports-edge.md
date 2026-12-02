# Findings: feat/reports-edge

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane KD3: D13 (reports on the generic edge, status counts, scoring progress). Test
`reports_are_read_on_the_records_edge_with_their_counts` in `crates/server/tests/reports.rs`; mutations in
`tests/mutations.d/planning-server.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kd3-5 | The back office's reports list had no edge to read reports from, nor counts by status, nor how far each section's scoring had come | Reports are on the generic records edge for reads (list, detail, count by status, export), under each reader's view: the site's coordinator, the author, nobody else's drafts; creates and plain updates stay the module's (`record.module_only`). A section's list row counts its score rows (`score_count`) as its reader sees them. The count lives on the section, not the report: the report is the scheduling module's and score rows are reporting's, which depends on scheduling (a report counting them would be a reverse dependency, refused at load like rep-8) | `reports_are_read_on_the_records_edge_with_their_counts`; mutations `report-edge-update-module-only`, `report-edge-create-module-only` | 012 | enforced (tier 1) |
| kd3-6 | Open, waiting on the orchestrator: the in-person report fields (subjects, feeling, comment) and the unscored count (a count condition testing for null), and G61's labels, all need columns or a kernel extension, so a migration number | — | — | 012 | closed by kd3-7 (reports-part2) |
