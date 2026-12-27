# Findings: lane K-MOB, kmob/client-diagnostics-5

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmob-27 | k-client-diagnostics part 3: the platform console had no way to read an agency's client diagnostics, and the read must come only from a support grant (decision O, 26 Dec) | The console opens an agency's client diagnostics only from a live support grant of the operator's own, and pages through older reports with the answer's `next`. | `spikes/s4-ui/test/console/support-diagnostics.spec.ts` (only the own live grant has the button; the read is the grant's path with no X-Tenant; older reports are read after the last shown and come below; a kind reads again; a closed grant says so and the grants are read again; a grant no longer live closes its panel; a late page of another kind is dropped; Older reports asks once at a time; a long message and stack wrap at 390 px; the fixtures build asks no server); mutations kmob-diag-console-mine, -live, -panel, -after, -append, -kind, -ended, -stale, -once, -tenant, -wrap, -wrap-stack | 029 | active |
