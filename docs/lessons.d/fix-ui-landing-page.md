# Findings: fix/ui-landing-page

Same columns as [lessons.md](../lessons.md). G12 on /app/ (demo pack): where a reader lands when the link names no
route.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| lp-1 | With no route in the link the app opened the tenant's declared home whether or not the reader could read anything on it (a tutor got an empty learners page), and a home that named no page made the compiler throw: the app showed its error screen | `page.home` resolves, per principal, to the declared home (`screens.home`, through its own variants) when it shows them something they may read, else to the first navigation item that does, else to the declared home; never to a page that does not exist. Screens that declare `page.home` variants keep choosing by them | `test/unit/landing.test.ts` (mutation `ui-landing-readable`); `test/live/app.spec.ts` "with no route in the link, each reader lands on the first page they may read" | 012 | enforced |
