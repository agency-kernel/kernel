# Findings: kgread/summary-lookup-field

Same columns as [lessons.md](../lessons.md). Review rev1 #61 on G41.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-summary-lookup-1 | A summary-only lookup was gated on the target's display, while a lookup may show another field of the target (G130): a field outside the summary would have shown through it | A lookup into a summary-read target shows what it shows (its `field`, else the display) only if that is in `access.summary` | `assessments.rs` `a_lookup_field_outside_the_summary_reads_null_for_a_guardian`; mutation `kgread-summary-lookup-field` | 004 | enforced |
