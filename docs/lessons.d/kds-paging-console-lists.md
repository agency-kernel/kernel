# Findings: lane K-DS (kds/paging-console-lists, ds-paging-web)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-pcl-1 | The console's shared lists read every list and every value of the open one at once, 200 a read, to show them | A list is read and shown a page at a time; only a change that depends on the whole list (a move, an add) reads it, when it is made | `test/console/screens/lists.spec.ts` "ONLY THE PAGE SHOWN IS READ", "NO VALUE TWICE OR LOST", "A MOVE GOES ON TO THE NEXT PAGE" | 035 | enforced |
| kds-pcl-2 | A change made on the next page while another was still being saved was dropped without a word: the queue knew only the rows of the page before | Rows read while a change is being saved join what the queue writes from, and an older answer never replaces a newer one | `test/console/screens/lists.spec.ts` "NO CHANGE IS DROPPED WHILE ANOTHER IS SAVED", "AN OLDER ANSWER NEVER REPLACES A NEWER ONE" | 035 | enforced |
