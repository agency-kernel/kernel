# Findings: kgap/form-show-if

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row k-form-show-if.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-form-show-if-1 | A form@2 field's `show_if` was kept by the schema, the validator and the compiler, but only the mock form evaluated it: the records forms on web and native drew the field always, and a create sent what it held | One runtime rule for both renderers (`hiddenFields`, CEL over `form`, the form's values): a hidden field is not drawn, a refusal at it shows at form level, and a create leaves it out of the body (`sentFields`), so a value typed before it was hidden is not written. A presentation rule only: the server decides what it accepts | e2e form-show-if.spec.ts on web and native (the records form, the API mocked with the blueprints' metadata): hidden, shown, not sent, sent; mutations kgap-form-show-if-web-drawn, -native-drawn, -create-sends-hidden | 012 | enforced |
