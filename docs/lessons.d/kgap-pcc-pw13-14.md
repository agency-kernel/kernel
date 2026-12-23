# Findings: kgap/pcc-pw13-14

Same columns as [lessons.md](../lessons.md). Lane K-GAP, gaps G-PCC-PW13 (setting labels in the reader's language) and G-PCC-PW14 (the
pinned actions column's surface).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-pcc-pw13-14-1 | `GET /v1/settings` answered every label in English, so a French reader saw English setting names on an otherwise French page. | A route that answers labels takes the reader's `?locale=` and resolves them with `Manifest::label_in`, as `/v1/meta` does; the client sends it the locale it already sends to the metadata. | `crates/server/tests/settings.rs` (labels for `fr`, `fr-CA` and an unknown locale); `test/unit/settings.test.ts` (the read and the dry run carry `?locale=`) | none | enforced |
| kgap-pcc-pw13-14-2 | The pinned actions column painted `surface.base` to hide the cells scrolling under it, but every table sits on a block painted `surface.raised`: the column drew as a band of its own and the header band broke above it. | A pinned cell paints the surface of what it sits on (the block's), never a fixed lower layer. | `test/e2e/table-fit.spec.ts` "the pinned actions column takes the surface of the block" (header and row, 1440 and 768 px) | none | enforced |
