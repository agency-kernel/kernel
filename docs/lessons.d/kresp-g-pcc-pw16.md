# Findings: kresp/g-pcc-pw16

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-PCC-PW16 (calendar layers read by overlap).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-pcc-pw16-1 | The calendar read each layer by its start date in the visible window only, so an item begun before the window was missing (holidays from 19 Dec to 4 Jan did not show in January), on web and native | A layer that declares an end reads what overlaps the window: it began before the window's end, and it ended on or after the window's start, or has no end and starts inside it. The end bound is typed as the end field takes it. A layer whose end its list does not filter on (not in the blueprint's `list.filter`) is read by its start, as the kernel refuses the whole read otherwise (rev8 #104). A layer with no end, and the block's own items, keep the read by start. The filter has one `or` inside the `and` (the kernel's default depth is 3) | unit calendar-overlap.test.ts; e2e calendar-layers.spec.ts PW16 web and native (begun before and ending inside, spanning the week, ended before), its mock now applying the filter as the kernel does and refusing a field outside `list.filter`, with a sessions layer whose end is not filterable; mutations kresp-pw16-* | - | enforced |
