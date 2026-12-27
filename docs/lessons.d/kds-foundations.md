# Findings: lane K-DS (kds/foundations, ds-foundations)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-fd-1 | A pack's theme is laid over the core tokens and may set a hundred values of the old look, so a new look made of core values alone would hardly show at a real agency | A look is complete and chosen by name (`look: modern`); an agency gives it its `brand` (colour, second colour, font) and its logo, and no other value of the pack or the agency is read | `test/unit/look.test.ts` "NO OLD AGENCY VALUE SHOWS IN MODERN", "NO OLD PACK VALUE SHOWS IN MODERN", "THE CLASSIC LOOK IS UNCHANGED", "THE SCREEN DOC NAMES THE LOOK'S SIZES"; `test/e2e/look.spec.ts` | 012 | enforced |
| kds-fd-2 | The design mixes its tones from the agency's colour with `color-mix`, which native does not have, and a pale colour gave text nobody could read | Tones are computed when the theme is built, the same for web and native, and moved until they are readable: an agency's colour is adjusted, never refused | `test/unit/look.test.ts` "EVERY AGENCY COLOUR IS READABLE", "THE AGENCY COLOUR READS AS TEXT", "TEXT ON THE COLOUR IN DARK IS THE 6% MIX", "web and native show the same values" | 012 | enforced |
