# Findings: lane K-DS (kds/fast-compile)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-fc-1 | The app build of an agency with 82 pages took a quarter of an hour: each document asked again, page by page, which pages its reader may open | What is the same for every document of a build is answered once, per reader, and kept only when certain | `test/unit/reachable.test.ts` "A CERTAIN ANSWER IS ASKED AGAIN", "A HOPE IS KEPT AS CERTAIN" | 012 | enforced |
| kds-fc-2 | An answer kept for one reader must never reach another | Kept answers are held by roles, size, client and locale, and never change a document | `test/unit/reachable.test.ts` "KEPT ANSWERS CHANGE A DOCUMENT" | 012 | enforced |
