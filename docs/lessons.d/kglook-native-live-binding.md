# Findings: lane KG-LOOK, kglook/native-live-binding

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-4 | kglook/native-live-binding (G43): the native records blocks built their query args themselves (fixed args and controls) instead of through the shared live hook's `bindingArgs`, so the page record's narrowing (`filter_from`, G81) never reached a native list: a block narrowed to the page record listed every row it could see, and asked even while the record was not read yet | A native records block asks through `recordsRequest`, which takes the args from the shared `bindingArgs` (fixed args, controls, then the narrowing no control replaces) and asks nothing while a narrowing value is empty; one args builder for both renderers | `test/unit/native-live-binding.test.ts` (fails on the old args: 2 of 3) | 012 | enforced |
