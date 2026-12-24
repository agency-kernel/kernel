# Lessons from boui/console-tenants

| # | Rule | Check | Status |
|---|---|---|---|
| boui-35 | When an endpoint lands, its fixture is compared with the handler before the page is wired: a fixture written ahead of the endpoint holds the planned shape, and the agency list's had drifted (domain, status, pack, time zone against environment, placement, suspended). A page also keeps no value that only the planned shape had (the overview read the zone from it): it falls back to what the endpoint does send. | `test/console/shell.spec.ts` (the product build reads `GET /v1/platform/tenants` with the token and no agency); `overview.spec.ts` (times fall back to UTC); showing an unknown environment as a known one, or leaving the list unwired, each fails them | new |
