# Findings: bos/filters-own (a list's own filters: their cost, panel, move and remove)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| filtown-1 | The pre-review found every filter of a list's own called gone while the catalogue loaded or failed, with the advice to remove it; the copy of the pack's filters made at click time, so a filter taken off meanwhile came back and a second add during the first save was lost; a rename in the draft hidden once the list had its own filters; and ids reused after a remove. | A missing catalogue is never read as a field gone. Every add is planned on the newest draft, the copy of the pack's filters included, and the page names a pack filter it could not copy. A filter of a list's own is named by the draft's word, else the catalogue's, else the pack's. An id is made once, from the field and the time. A field the list does not take yet is timed before it can be added; one too slow cannot be, and nothing is added while the answer is awaited. | `screens/filters-add.spec.ts`; mutations `bos-filters-count-block`, `-cost-refused`, `-cost-declared`, `-own-keep-one`, `-id-new`, `-draft-word`, `-gone-loaded`, `-add-newest`, `-not-copied`, `-cost-asking` | 039 | rule |
