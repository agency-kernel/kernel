# Findings: lane K-DS (kds/components, ds-components)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-co-1 | Only the main button answered the pointer; other buttons, fields, tabs and choices drew nothing under it, while pressed or while a save ran, and each block picked its own colour for the chosen option | What a control draws under the pointer, pressed, running, chosen or toned is a value of the look, on web and native, and its label stays readable on all of them; the classic look's values are what it drew before | `test/unit/components-look.test.ts` "THE CLASSIC LOOK KEEPS ITS PARTS", "READABLE IN EVERY STATE", "THE CHOSEN KEEPS THE BRAND COLOUR"; `test/e2e/gallery.spec.ts` "EVERY KIND ANSWERS THE POINTER", "A NATIVE CONTROL ANSWERS", "THE RING ENDS WITH THE SAVE" | 012 | enforced |
| kds-co-2 | A new look can hide a control nobody thought of, and no page showed every block | The gallery shows every block of the schema from one set of page files, and each look must offer the same controls on it, on web and native, wide and narrow | `test/unit/gallery.test.ts` "EVERY BLOCK IS IN THE GALLERY"; `test/e2e/gallery.spec.ts` "NOTHING IS LOST IN MODERN" | 012 | enforced |
| kds-co-3 | A page whose chooser sets its number of columns stopped the build command with a crash: the check read any `columns` as a list of fields; the chooser's own tests never ran that check | A check reads a prop only in the shape it expects, and a test page passes the command's whole check, not only the bundle's | `test/unit/gallery.test.ts` "THE GALLERY PASSES THE COMPILER'S CHECK" | - | enforced |
