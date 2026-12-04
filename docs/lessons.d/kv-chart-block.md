# Findings: kv/chart-block

Same columns as [lessons.md](../lessons.md). Lane KV: the chart block (`chart@1`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kv-7 | A dashboard needed charts of grouped counts, some of them narrowed by a filter control, and the UI had no chart block | `chart@1` draws counts grouped by one field (`by`), one count query per entry of `counts` (the chart's query unless an entry names its own, its own args and category field), as bars, stacked bars, columns, a line or a donut, with a legend. Colours are tone registry names, never values. A filter control's filter is ANDed to each count's fixed one, never replacing it. A failed or refused count makes the whole chart an error (a chart missing one count would show wrong proportions); nothing counted shows the empty text | `spikes/s4-ui/test/unit/chart.test.ts`, `test/e2e/chart.spec.ts` (mutation `kv-chart-filter-anded`) | 012 | enforced (web renderer); no native chart (not needed); schema lines and i18n keys join through lane UIFIX |
| kv-8 | Grouped counts come back in the server's order, and a reference category's name is known only after a second read | Categories are ordered by total, then name, then value, and cut to `top` (10 by default, at most 50). Names of reference categories are read for the chosen categories only (one list read with an `in` filter over them); naming them never changes which categories were chosen | `test/unit/chart.test.ts`, `test/e2e/chart.spec.ts` (mutations `kv-chart-tie-by-name`, `kv-chart-cut-kept`) | 012 | enforced |

## Gaps (kernel; not patched here)

| # | Missing | Exact read needed | Why |
|---|---|---|---|
| kv-gap-1 | A grouped count over a reference field. `GET /v1/records/{entity}/count?by=<field>` refuses any field that is not a text column (`list.not_filterable`), so a ref such as an org unit or a group cannot be a category | `GET /v1/records/{entity}/count?by=<ref_field>` with `<ref_field>` in the blueprint's `list.filter`, answering `{ total, by: { <ref_field>: { <target id>: n } } }`, under the same filters, access and masks as today's grouped count. Rows whose target the reader cannot see are counted under one key that reveals no id (e.g. `"_hidden"`), as reference filters already hide ids | The chart's categories (count per org unit, per group) are references in every pack |
| kv-gap-2 | Names of the chosen categories. The chart reads them through a list query of the target entity with `{"field": "id", "op": "in", "values": [...]}`; `id` is not in a blueprint's `list.filter`, so the read is refused and the chart falls back to showing ids | Either `id` filterable (`in`) on every entity's list, or the grouped count above answering a label per key (`by_label: { <ref_field>: { <id>: "<label>" } }`, the target's display field, only for targets the reader can see) | Without names the category tooltip shows an id |
| kv-gap-3 | A count per period (by day, week or month of a date or timestamp) | `count?by=<date_field>:<month\|week\|day>` in the tenant's zone, keys `YYYY-MM[-DD]` | Line charts over time; not needed for the first two dashboard charts |
