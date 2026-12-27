# Findings: lane K-DS (kds/native-font, ds-phone-feel)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-nf-1 | The phone app named the look's font and never loaded it, and many of its texts named none | A text or an input of the phone app comes from `native/src/text.tsx`, which gives it the theme's font; in a browser the brand's font sheet is linked | `test/e2e/native-font.spec.ts` "ANOTHER FONT", "THE FONT ARRIVES"; `test/unit/native-font.test.ts` "TEXT WITHOUT THE LOOK'S FONT" | 012 | enforced |
| kds-nf-2 | A device knows a font only by a file in the app's binary, one per weight, and not a browser's list of names | The app ships a file for every weight in use; a device takes the list's first shipped name, else its own font | `test/unit/native-font.test.ts` "THE LOOK'S FONT ON A DEVICE", "NO FILE FOR THIS WEIGHT", "A LIST OF FONTS GIVEN TO A DEVICE", "A FONT READ PAST familyFor", "THE FONT SHEET IS LINKED" | 012 | enforced |
