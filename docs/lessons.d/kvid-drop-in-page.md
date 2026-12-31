# Lessons of kvid/drop-in-page (f-permanences, step 5a)

| # | Rule | Check | Status |
|---|---|---|---|
| kdp-1 | The drop-ins page reads `GET /v1/drop-ins` only through a tenant query of kind `drop_ins` that Cedar allows the role; the `drop-ins@1` block takes no other kind, and a role without the query gets neither the block nor its menu item. Which sessions, for whom, stays the kernel's. | `spikes/s4-ui/test/unit/drop-ins.test.ts`, `test/e2e/drop-ins.spec.ts`; mutations kdp-records-read-asks-cedar, kdp-block-reads-its-kind | active |
| kdp-2 | A block whose texts it asks for by key (`ctx.s`) needs its key family in the compiler's `RUNTIME_FAMILIES`, or the document ships without them and the page shows keys. | `drop-ins.test.ts` (the French `drop_ins.now`) | active |
| kdp-3 | A block that reads a module's route is in that module's `provides.blocks`, so it and its menu link go when the module is off; a module test that compiles for the first role set only cannot see a block of another role. | `spikes/s4-ui/test/unit/modules.test.ts` (as a tutor); mutation kdp-module-takes-block | active |
| kdp-4 | A block that reads again on a clock and on page return keeps only the latest read's answer, and a read that does not reach the server keeps what was shown (the inbox's `followInbox` pattern). | `spikes/s4-ui/test/unit/drop-ins-live.test.ts`; mutations kdp-late-answer-dropped, kdp-failed-read-keeps-screen | active |
