# Findings: feat/engagement-counts

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane KD3: D14 (a pair's counts), G59 (in-person pairs per session: the grouped list, no new data). Test
`a_pair_counts_its_sessions_and_reports_as_its_reader_sees_them` (server); mutations in
`tests/mutations.d/planning-server.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kd3-4 | The pairs list could not show sessions done and planned, nor reports: a read-model count had no condition, and a report did not name its pair | A pair counts its sessions by state with the count `where` of main (D2, pc-1: listed options or lifecycle states, checked at load, under the reader's view of the counted rows; D14 first had its own equality form, dropped at rebase so there is one). A report copies its session's pair at create (the module's draft; a record rule refuses another, `report.occurrence_mismatch`; locked after), so a pair counts its reports; the timer that drafts it already reads every record of its agency (`system-timer-read`), so the reference check needs no new grant. Reports written before 0016 have no pair (not counted) until a repair command fills them (GT12) | `a_pair_counts_its_sessions_and_reports_as_its_reader_sees_them` (admin 2 done, 1 planned, 2 reports; the site-A coordinator who does not see the site-B session counts 1 and 1; a guardian counts the signed report only); mutations `pair-count-where`, `pair-count-under-view`, `report-pair-is-the-sessions`, `report-pair-fixed`, and `occurrence-pair-read-as-caller` (owed by D12, kd3-3: with the timer's view of pairs, a pair read as the timer would answer a hidden pair's mismatch instead of 404) | 004, 012 | enforced (tier 1) |
