# Findings: kresp/g-pcc-pw14

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-PCC-PW14 (the table frame broken by the pinned actions cell).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-pcc-pw14-1 | The table frame was an inset box-shadow on the scrolling box, which paints under the box's children. The pinned actions cell has an opaque surface (G-RESP-2), so the frame's top and end edges stopped where it started, on every list with row actions. A first check looked at the header rule and row lines instead, which were whole | A line that must run on over a pinned or opaque cell is drawn outside the cells' area: the table frame is a border of its box, not an inset shadow. A pixel check of a line uses a test colour that shows against any surface, so the theme's colours cannot hide a fault | e2e table-fit.spec.ts PW14 (the frame's top above "Actions" and a plain header cell, its end edge beside the pinned cell, at 1650, 1440 and 768 px; header rule and row lines under the pinned cell); mutation kresp-pw14-frame-over-cells | - | enforced |
