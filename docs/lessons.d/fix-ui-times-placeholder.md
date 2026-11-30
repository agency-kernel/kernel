# Findings: fix/ui-times-placeholder

Same columns as [lessons.md](../lessons.md). G19 and a ref-picker nit from the demo pack.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| tz-1 | G19: the `time`, `datetime-short` and `date` formats printed UTC (`timeZone: 'UTC'`): a session at 18:01 in Paris showed 17:01 | An instant shows as a wall time in the record's zone (`zone_field` on records tables, details, forms and calendars, e.g. a session's `time_zone`), else in the reader's; never in UTC. A calendar date (`YYYY-MM-DD`) is that date in any zone; an unknown zone is the reader's. The validator checks a `zone_field` is a column of the block's query | `test/unit/format.test.ts` (Paris on both sides of the 28 March 2027 change, a Tokyo reader; mutation `ui-format-in-zone`); `test/e2e/renderer-fixes.spec.ts` "G19" (a New York reader sees a London session at 16:00 in the list and the detail; mutation `ui-records-zone-field`) | 012 | enforced |
| tz-2 | A ref-picker without a `placeholder` showed its string template unfilled (`Rechercher : {label}`) | The default placeholder names the field (`picker.search` with its label), or is a plain localised "Search…" (`picker.search_plain`) when the field has none | `renderer-fixes.spec.ts` "a ref-picker without a placeholder..." (en and fr; mutation `ui-picker-placeholder-filled`) | 012 | enforced |
