# Findings: feat/ui-calendar-layers

Same columns as [lessons.md](../lessons.md). B9: calendar layers.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| cl-1 | A calendar showed one source; holidays and personal notes needed pages of their own | A records calendar shows its own items plus `layers`, each with its own query (pruned and checked like any query), event fields, zone and link, shown or hidden by the reader (`default_on`), coloured by a tone of the registry (`tone`, per item `color_by`; only `var(--token)`, never a colour literal), with a legend, and filtered by a value the reader picks where the layer offers one (`choose`: a holiday layer's `zone`, sent as `f.zone`). A layer given as dates only is all-day: no time, each of its days, a single day included. A layer whose read is refused shows nothing and breaks nothing, as one with no items | `spikes/s4-ui/test/e2e/calendar-layers.spec.ts` (mutations `ui-calendar-layer-toggle`, `ui-calendar-all-day`, `ui-calendar-layer-choice`) | 012 | enforced (renderer); the `layers` prop joins the calendar's schema after the schema split |
