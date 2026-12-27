# Findings: lane K-DS (kds/bundle-2)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-mn-1 | The phone app's `media@1` drew one column of rows on every screen and left out two options of the block: `variant: gallery` and `icon` | The phone app draws both layouts and the icon, in as many columns as the web | `test/e2e/media.spec.ts` "THE SAME COLUMNS", "THE ICON WHERE NO PICTURE IS"; `test/unit/media.test.ts` "ONE WIDTH FOR WEB AND PHONE" | 012 | enforced |
