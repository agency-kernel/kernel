# Lessons of kresp/k-link-show-if

| id | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-link-show-if-1 | An action outside a table (a page header's, a detail's) held its `show_if` only when it was a command: the web and native buttons drew a route or a link whatever its rule said, and the compiler dropped a link's client-side rule (G-PCL-25) | Every action kind the schema gives a `show_if` holds it on every renderer, checked before the kind is drawn, also where a block draws an action itself (a card's icon action); the compiler passes a client-side rule on every kind it keeps | unit `link-show-if.test.ts`, e2e `page-header.spec.ts` "G-PCL-25" (web at 375, 768 and 1440 px, native) and `widget-card.spec.ts` "G-PCL-25" (an icon action a card draws itself); mutations `kresp-k-link-show-if.yaml` |
