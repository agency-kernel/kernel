# Lessons from kds/calls-from-routes

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-fa-1 | A page could name a server write only once somebody copied its inputs into `calls.yaml`: 6 routes had an `input:` and no call, and a copied type or option could go its own way | A write's `input:` in `routes.yaml` makes the call and is its only source; `calls.yaml` says what a screen adds, and may ask for more, never for something else | `test/unit/calls.test.ts`; mutations `kds-fa-*` | 012 | enforced |
