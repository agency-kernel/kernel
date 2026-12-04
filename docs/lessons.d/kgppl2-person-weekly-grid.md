# Findings: kgppl2/person-weekly-grid

Same columns as [lessons.md](../lessons.md). The weekly grid (B4) on one person's availability (G80).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgppl2-grid-1 | The product app compiles every block in (no compile-time access answers), so a grid offered Add and Remove to every reader | Writes follow the server's answers: Add only when the list says `can.create` for the create command, Remove only on rows whose `_can` names the remove command; the server refuses either way | `test/e2e/weekly-grid.spec.ts` (read-only when the server does not let write); `test/live/weekly-grid.spec.ts` (the tutor reads their own windows read-only) | — | enforced |
| kgppl2-grid-2 | Windows are keyed by a person's linked user (`availability.party_id`); a person just created has none, and an empty `f.party_id` would list every window the reader sees and a create would send no party | A grid whose filter args bind to nothing reads nothing, offers no write, and says which field to set first | `G80: a person with no linked user yet` (mocked; fails without the guard); live test, first step | — | enforced |
| kgppl2-grid-3 | Live tests that add a page must also add its queries, commands and role grants to the served tenant data: the records runtime still decides queries from it, and a refused query reads as an empty, read-only grid | Route `data/<tenant>.json` with the added page's queries, commands and cedar, as the mocked tests do | `test/live/weekly-grid.spec.ts` | — | noted |
