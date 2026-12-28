# Findings: lane K-DS (kds/components, ds-components)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-co-2 | A new look can hide a control nobody thought of, and no page showed every block | The gallery shows every block of the schema from one set of page files | `test/unit/gallery.test.ts` "EVERY BLOCK IS IN THE GALLERY" | 012 | enforced |
| kds-co-3 | A page whose chooser sets its number of columns stopped the build command with a crash: the check read any `columns` as a list of fields; the chooser's own tests never ran that check | A check reads a prop only in the shape it expects, and a test page passes the command's whole check, not only the bundle's | `test/unit/gallery.test.ts` "THE GALLERY PASSES THE COMPILER'S CHECK" | - | enforced |
