# Findings: ksrc/lookup-adapter, ksrc/lookup-address (choice sources, address lookup)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-1 | Interrupted test runs left 576 databases on the test server's memory disk; the next full run lost 121 tests to "No space left on device", each looking like a failure of its own | When many unrelated tests fail within a tenth of a second, read one panic before any code; `tools/cloud-test/setup.sh reset` gives a clean server | none, a habit | - | open |
