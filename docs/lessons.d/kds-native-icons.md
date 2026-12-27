# Findings: lane K-DS (kds/bundle-2)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-ni-1 | The phone app's menu drew icons, but the `Icon` its blocks use was still the empty stand-in of the time before icons: a header, a card, a choice, a pill, an empty list and a section title showed none, and a cell, a records tile and the mode switch did not ask for theirs | One icon component on native (`native/src/theme/Icon.tsx`), for the menu and the blocks, in the page's text colour or in the tone of what it belongs to | `test/unit/native-icons.test.ts`; `test/e2e/{tiles,cells,page-header}.spec.ts` "THE PHONE DRAWS THE ICON" | 012 | enforced |
