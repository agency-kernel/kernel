# Findings: an uploaded picture on the media card (k-background-upload)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| bop-bg-4 | An uploaded file has no public address, and the app's page policy (`default-src 'self'`) refuses a `blob:` image, so neither an `img` address nor an object URL can show it | A stored picture is read with the person's own sign-in and drawn on a canvas; the page policy is not loosened for it. An address always wins, so a refused address keeps its note | `test/unit/media-card.test.ts`, `test/e2e/media-card.spec.ts` (read with the sign-in, drawn; unreadable and missing ones say so); mutations `bop-bg-card-*` | 031 | enforced |
