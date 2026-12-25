# Findings: kgap/route-form-time

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-route-form-time (G-PCW-36).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-route-form-time-1 | A module route's minutes after midnight (`matching.propose`'s `start_minute`, `end_minute`) were a plain int in `calls.yaml`, so a route form drew a number box and staff typed 1050 for 17:30. Records forms had the time-of-day widget (G62); route forms did not. | A route input carries the same `widget: minutes` mark as a records field, on an int only (refused at load otherwise): drawn as a time of day, web and native, and sent as its minutes; a time that does not read as one goes as typed, for the route to refuse at the input. | `test/unit/route-form.test.ts` (ROUTE TIME: 17:30 IS NOT SENT AS 1050, A WIDGET ON TEXT), `test/e2e/route-form-time.spec.ts` (NOT A TIME FIELD) | - | enforced |

A value the page fixes (route-form `values`) is what a record holds, minutes, and is sent as such, never read as a typed time (rev8 #447). Limit, as on records forms: the web time input stops at 23:59, so an end at midnight (1440, which the matcher takes) cannot be typed on the web; native HH:mm takes 24:00.
A fixed minutes value in whole minutes is sent as its number; one the page writes as a time of day (17:30) goes through the time widget, never `Number()`, which would send a null (rev5 #461).
