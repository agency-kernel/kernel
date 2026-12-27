# Findings: lane K-DS (kds/bundle-1)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-b1-1 | A long name, or a person with several roles, in the header's user menu scrolled the page sideways and took two lines | The button takes at most half the bar and ends in an ellipsis on one line; its accessible name keeps the whole text | `test/e2e/user-menu.spec.ts` "A LONG NAME STAYS INSIDE THE WINDOW", "ONE LINE" | 012 | enforced |
| kds-b1-2 | On a phone the web app's "More" menu lay in one row, wider than the window, and in the phone app a long one grew past the top of a low window: some entries were out of reach | The entries stand one under the other, inside the window, and scroll when it is low, web and native | `test/e2e/nav-more.spec.ts` "ONE UNDER THE OTHER", "WIDER THAN THE WINDOW UNDER MORE", "OUT OF REACH UNDER MORE" | 012 | enforced |
| kds-b1-3 | With the entries of "More" in rows, a count on the icon lay over the label | A count under "More" stands clear of the label | `test/e2e/nav-badges.spec.ts` "THE COUNT IS CLEAR OF THE LABEL UNDER MORE" | 012 | enforced |
