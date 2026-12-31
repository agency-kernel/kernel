# Findings: lane K-DS (kds/bundle-9)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-b9-1 | The phone app drew eleven blocks its client list left out, so an agency's pages said "needs a newer version of the app" in their place, the filters on 44 pages | A block the app learns to draw is added to the newest app's client list in the same change | `test/unit/native-blocks.test.ts` "A BLOCK THE APP DRAWS IS NOT SENT TO IT" | 012 | enforced |
