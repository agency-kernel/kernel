# Findings: kgses/period-edge

Same columns as [lessons.md](../lessons.md). G17: periods on the generic records edge, so a form picks a period from
a period list query (the series create form).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgses-period-1 | A form could not pick a series' period: periods were reachable only through the module's `GET /v1/periods`, which no records query reads | `period` is on the records edge for reading (`generic_api`, a `{name}` display, list search, filters on unit, kind, status and dates, sort by dates and name, default `starts_on`); its creates and updates stay on the module's route and its checks, so the edge refuses both (`record.module_only`) | `crates/server/tests/planning_server.rs` `periods_are_read_on_the_records_edge_and_written_by_the_module`; `spikes/s4-ui/test/unit/directory.test.ts` (the series form's period source compiles); e2e `session-create.spec.ts`; mutations `period-edge-create-module-only`, `period-edge-update-module-only` | 021, 024 | enforced |
| kgses-period-2 | The brief asked for coordinator-scoped period reads, but every member already reads every period of their agency (`members-see-periods`), and Cedar's `in scope` covers the units below a coordinator, never the network-level school year above a site | Orchestrator answer (inbox kgses #5): periods are agency reference data, read by every member of the agency and by nobody of another; no scope narrowing, so no `policies.d/period.cedar`. Another agency's period answers like an unknown id (404, the same body) | same test: the other agency lists its own period only, and its period answers as unknown | 004, 021 | enforced |
