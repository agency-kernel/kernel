# Findings: lane K-MOB, kmob/client-diagnostics-3

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmob-26 | k-client-diagnostics part 1b (rev6 kmob #209, orchestrator #97): the operators' read of a tenant's diagnostics was a standing read of a tenant table, which ADR 029 item 2 does not allow; the owner said no to an exception (26 Dec, decision O) | An operator reads a tenant's client diagnostics only under a live support grant of their own for that tenant, through the support door (`Kernel::support_session`: the grant asked again, the audit row committed first, a read-only session): `GET /v1/platform/tenants/{id}/support/{grant}/diagnostics`. | kernel `tests/platform_support.rs` an_operator_reads_diagnostics_only_under_their_own_live_grant, server `tests/platform.rs` an_operator_reads_a_tenants_diagnostics_only_under_a_grant; the door's own walls by bop-support-*; mutations kmob-diag-support-kind, -path, -since, -week, -hour, -limit, -more, -order, -unknown, -cap, -after, -hour-cursor, -id-order, -after-http, -next-http; kernel diagnostics_of_one_hour_page_past_the_list_max; the query (keys refused, `since` from its hour, `more`, `next` and `after` past the limit) is described in the module docs of kernel `diagnostics` | 029 | rule |
