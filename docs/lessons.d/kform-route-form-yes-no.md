# Findings: kform/route-form-yes-no

Same columns as [lessons.md](../lessons.md). Lane K-FORM, k-route-form-yes-no (G-PCW-42).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-route-form-yes-no-1 | A route's yes/no input (`allow_closed_day`) had no type in `calls.yaml`, so no page could offer it; as a text it would have been sent as `"true"` and refused | An input is declared with the type its route reads. `bool` is a checkbox, sent as a boolean; declared `required` it starts at no and is always sent, else it says "not set" and is left out | `test/unit/route-form-start.test.ts` "YES NO"; `test/e2e/route-form-yes-no.spec.ts`; mutations `kform-route-yes-no-*` | 012 | enforced |
