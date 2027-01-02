# Findings: lane K-DS (kds/lists, ds-lists)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-li-1 | A list too wide for its frame dropped columns by itself | In a look with a fixed frame no column is dropped: the list scrolls sideways with the header and the name in sight | `test/e2e/list-tools.spec.ts` "ALL COLUMNS STAY", "THE HEADER STAYS IN SIGHT", "THE NAME STAYS IN SIGHT" | 012 | enforced |
| kds-li-2 | A menu inside a scrolling frame is cut by it, one that closed on any scroll closed while its row was still moving into place, and one higher than the room beside its button put its first actions outside a low window | A row's one menu holds every action the row shows, stands over the frame inside the window, and goes with its row | `test/e2e/list-tools.spec.ts` "EVERY ROW ACTION IS IN THE MENU", "THE MENU IS INSIDE THE WINDOW", "EVERY ACTION IS IN REACH ON A LOW WINDOW", "THE MENU GOES WITH ITS ROW", "THE BUTTON CLOSES ITS MENU" | 012 | enforced |
| kds-li-5 | A list cut to the window's height was cut on paper too, where nothing scrolls | What a look cuts to the window is whole in print | `test/e2e/list-tools.spec.ts` "A PRINTED LIST HAS EVERY ROW" | 012 | enforced |
