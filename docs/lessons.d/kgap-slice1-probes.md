# Findings: kgap/slice1-probes (the scope probes run four at a time)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-slice1-probes-1 | `server::slice1` `same_tenant_scope_probes` was the test still running when merge-run shards hit their limit, twice on 1 Jan (runs 53097471729, 53120595834), and each time the whole batch was lost and bisected. It sends one request per `{id}` route, per probe person and per foreign record, one after the other: 536 requests, 32 s of its 39 s locally. The count grows with every new route. | A generated probe sweep runs its requests side by side, up to the test kernel's pool size (4), and keeps one assertion per request. | The test fails when no two probes were ever in flight at once ("THE ID PROBES RAN ONE AT A TIME AGAIN"), mutation `slice1-probes-overlap`. Mutation `detail-scope` proves a foreign record reached on the detail path still fails it. | - | proposed |
