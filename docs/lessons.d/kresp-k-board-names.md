# Findings: kresp/k-board-names

Same columns as [lessons.md](../lessons.md). Lane K-RESP, follow-up of review #447 on kresp/k-board-follow.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-board-names-1 | A board read its names list until it had as many rows as ids asked: where a key has more than one row (a person with several accounts), the later people read "Unnamed" and nothing said so. Three lines (the native "not read" text, a failure of the columns' list alone, the names kept during a read again) had no test. | A list read by a set of ids is read to its end (the answer's `total`, else an empty page), never to a count of rows taken from the ids; a page that brings no row not read before ends the read, said as a failure, so a server that does not move with `offset` never makes it endless. Each message a renderer can show, and each source of it, has its own test. | `test/unit/board.test.ts`, `test/e2e/board.spec.ts`, mutations `tests/mutations.d/kresp-k-board-names.yaml` | - | new |
