# Findings: kgap/bundle-2b

Same columns as [lessons.md](../lessons.md). Lane K-GAP, G-PCB-20 and G-PCL-10: renderer (`spikes/s4-ui`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bundle-2b-1 | A sessions list could show one instant (`datetime`, `when`) or a span of calendar dates (`date_range`), never a start with its time range, so the column read only the start | A column over two instants uses `format: datetime_span` with `range.to`: the long date of the start, both wall times in the record's zone, the end's date only when it is another day | `test/unit/formats.test.ts` G-PCB-20; mutation `ui-date-range-column-both-fields` now mutates `PAIR_FORMATS` | - | enforced |
| kgap-bundle-2b-2 | A section had no title of its own (dashboards used a notice per section title); a region holding a count query as a plain `count: <query>` key would have been dropped whole, icon and title too, for a reader who may not run the query, because the walk denies the object holding a denied reference | A region `title` draws its label as a section title from `section.title.*`; an optional reference sits in its own object (`count: { query }`) so a denial drops only that object | `test/unit/section-title.test.ts` (manager keeps the title without the count), `test/e2e/section-title.spec.ts` | - | enforced |
