# Findings: fix/ui-app-followups

Same columns as [lessons.md](../lessons.md). The kernel#61 review follow-ups on the product app (rows of
`feat-ui-product-app.md`: pa-1, pa-2, pa-5).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| af-1 | GA22: the `#token=` hand-over is not tied to a sign-in the tab started, so a link can sign a reader's tab in as someone else (login CSRF) | A sign-in sets a nonce in the tab's sessionStorage before it redirects, and `takeToken` takes a token only with that nonce, then forgets it | none yet | 012 | open: lands with the browser sign-in (the demo's sign-in links hand the token over without a nonce today) |
| af-2 | An undecodable `#token=` threw before the address bar was cleared, so the malformed token stayed in the URL and the history | The fragment leaves the address bar first, whatever it holds; an undecodable token signs nobody in, an undecodable route is dropped | `spikes/s4-ui/test/unit/app.test.ts` "a malformed fragment leaves the address bar too" (mutation `ui-token-malformed-cleared`) | 012 | enforced |
| af-3 | The product build emptied whatever directory `--out` named | `--out` must lie under the spike's `out/`, else the build stops before deleting anything | `app.test.ts` "a product build is refused..." (mutation `ui-product-out-guard`) | 012 | enforced |
| af-4 | The app's files were checked against the size cap only after being read, and copied on every request | A file's size is checked before it is read; the files are kept as shared bytes, cloned by reference per request | `crates/server/src/ui.rs` "a build past its caps is refused before it is read" | 012 | enforced |
| af-5 | The screenshot spec still passed the token in the query string (reverted by mistake while restoring regenerated screenshots) | It signs in through `test/sign-in.ts` like every browser test; regenerated screenshots are restored by `*.png` only | `test/shots/learners.shots.spec.ts` | 012 | enforced |
