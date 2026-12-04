# Findings: kn3/guardrails

Same columns as [lessons.md](../lessons.md). Keeping the usager app (spikes/s4-ui/native) buildable for a device while
its only run so far is the web export.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kn3-3 | The usager app is shown and tested only as its web export, where react-native-web runs in a browser: a `window`, `document` or storage read in native code works there and breaks the iOS and Android bundles, and nothing on a push would see it | Native code reads no DOM. A browser-only file is a `.web.ts(x)` with a device sibling, declared with its reason in `native/web-only.json`; every push builds the iOS and Android bundles (Metro and Hermes) | `test/unit/native-no-dom.test.ts` (a TypeScript scan of native/src, native/app, native/entry.ts and the blocks' native files, with self-tests, including the global object through a cast, `self`, `global` or an alias; stale or reasonless entries fail); s4-checks step `npm run -s check:native-bundle` | 012 | enforced |
