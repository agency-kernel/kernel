# Findings: kform/page-calls-family

Same columns as [lessons.md](../lessons.md). Lane K-FORM, k-page-calls-family.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-page-calls-family-1 | `POST /v1/children` and `/v1/bookings` were on main for days and no page could use them: nothing declared them as calls, and the open meetings are no entity's list | A route meant for a page is done when a page test uses it: its call is in `calls.yaml` (an input the route reads inside an object says `under`), and a read that is no records list has a query kind that names its fields | `test/unit/family-calls.test.ts`; `test/e2e/family-calls.spec.ts` on web and native; mutations `kform-family-*` | 012 | enforced |
