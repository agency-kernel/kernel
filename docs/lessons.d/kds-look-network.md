# Lessons from kds/look-network

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-ln-1 | Without network a page went on showing old data and nobody was told | The shell says it while there is no network: a browser says so itself, on a phone's app a request that met no network does and the next answer takes it back; unknown counts as online | `test/unit/network.test.ts`, `test/e2e/offline-queue.spec.ts`; mutations `kds-ln-phone`, `kds-ln-browser` | 012 | enforced |
| kds-ln-2 | The server sent when a booking closes and how many meetings are still to book, and no page could show either | A bookings query may ask `closes_at` and `to_book`; a menu badge may count `to_book`, on a bookings query only | `test/unit/nav-badge.test.ts`; mutation `kds-ln-book` | 012 | enforced |
