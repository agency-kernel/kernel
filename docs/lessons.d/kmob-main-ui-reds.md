# Findings: lane K-MOB, kmob/main-ui-reds

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmob-5 | x-main-ui-reds: two S4 tests were red on clean main, seen by several lanes, because CI did not run them. `native-blocks.test.ts` failed once the web registry gained chart@1, route-form@2 and inbox@1 with no native block and no pending entry. `session-create.spec.ts` G56 failed once the planning call took the pair (`engagement_id`, G-PCB-11) and the e2e list of inputs was not updated | A test that guards a cross-renderer or a cross-lane contract runs in CI, or its file says why not. A web block lands with its native block or a pending entry with its reason. Native route-form@2 is the same form with the page's fixed inputs (`fixedForm`, as on the web) | s4-checks.yml runs `native-blocks.test.ts` and `native-route-form.test.ts` in the fast step; `native-route-form.test.ts` "route-form@2 (G56)", what is shown and what is sent (`routeForm`, mutation `kmob-native-route-form-fixed`, rev8 #85); `session-create.spec.ts` stays manual with the rest of the S4 Playwright suite and says so in its header | - | enforced for the unit tests; the e2e spec by hand |
