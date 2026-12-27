# Findings: krpt/compare-block (records side by side)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-23 | Assessments of one pupil at several moments could only be listed one under the other, or read page by page: no block put records in columns (G-PCL-22). The list of a record's children was already there (`filter_from`, G81) | A block that lays records in columns reads one list under the reader's view, narrowed to the page's record, and drops the rows of the record before while it asks for another's; it says how many records it leaves out, and on a phone it lists each field with its value per record instead of scrolling sideways | `test/unit/compare.test.ts`, `test/e2e/compare.spec.ts`; mutations `ui-compare-*` | | enforced |
