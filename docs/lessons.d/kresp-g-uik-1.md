# Findings: kresp/g-uik-1

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-UIK-1 (UI parity audit 22 Dec).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-uik-1-1 | Create and edit forms looked bare on every list page: groups were a heading over a grid, and the only way to open one was a 32 rem side drawer; an earlier note wrote this off as page structure, so no row owned it | How a form is presented is config: a group's `variant: card` (icon, overline, description), a field's `span`, and a drawer region's `presentation: inline` (a panel where the page lays it out, focused when it opens); the renderer never picks one per page | e2e form-section.spec.ts at 375, 768 and 1440 px (panel above the list and not a dialog, focus, cards, 3/2/1 columns, span, no sideways scroll), unit form-section.test.ts; mutations kresp-uik1-* | 012 | enforced |
