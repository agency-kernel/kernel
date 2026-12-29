# Findings: lane K-DS (kds/nav, ds-nav)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-nav-1 | A page with its own header drew its title lower than a page without one, and the shell's controls stood between the two | Where the shell's controls stand is a value of the look (`layout.controls`); with them in the side menu every page has its title at the same place, and on a phone under the bar | `test/e2e/gallery.spec.ts` "THE TITLE STAYS IN ITS PLACE" | 012 | enforced |
| kds-nav-2 | Controls moved to the foot of the side menu left the window on a long page, pushed entries out of a low one, and their lists opened under the page (a sticky menu ranks all it holds) | The side menu is as high as the window: its entries scroll, its controls stay, and their lists open upwards, over the page; a rail in a low window scrolls whole; the search dialog is drawn outside the menu | `test/e2e/gallery.spec.ts` "THE CONTROLS STAY IN SIGHT", "EVERY ENTRY CAN BE REACHED", "THE ACCOUNT LIST IS OVER THE PAGE", "THE SEARCH IS OVER THE PAGE", "ROOM FOR THE ENTRIES" (a rail too, high and low) | 012 | enforced |
| kds-nav-4 | With a long name the account button grew out of the side menu and lay over the page, and a long account list started above a low window. No test saw it: the menu the gallery drew had no name, one entry and no languages | What the gallery draws is the fullest case an agency may have: a long name and role, as many entries as allowed, two languages; every control stays inside the menu and every list inside the window | `test/e2e/gallery.spec.ts` "THE CONTROLS STAY INSIDE THE MENU", "THE ACCOUNT LIST STARTS INSIDE THE WINDOW" | 012 | enforced |
