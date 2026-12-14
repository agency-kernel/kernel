# Findings: kgcfg/ref-count-by (G-PCA2-9, charts count by a reference field)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgcfg-rc-1 | A chart could count only by a text field: `/count?by=` refused a reference such as a school with `list.not_filterable`, and a hidden-data test pinned that refusal as the reason the probe could not leak | A grouped count takes a declared reference field (category = the referenced id, read as text) and runs under the same access residual as every count; the hidden-data probe now asserts the hidden unit is no category, and a manager who sees it counts it | `site_records_follow_the_unit_reach`; mutations `ref-count-by-residual`, `ref-count-by-allowed` | - | enforced |
