# Findings: ksrc/lookup-adapter, ksrc/lookup-address (choice sources, address lookup)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-1 | Interrupted test runs left 576 databases on the test server's memory disk; the next full run lost 121 tests to "No space left on device", each looking like a failure of its own | When many unrelated tests fail within a tenth of a second, read one panic before any code; `tools/cloud-test/setup.sh reset` gives a clean server | none, a habit | - | open |
| ksrc-2 | A lookup needs a host, and a host taken from a setting or a tenant would let either steer the server's requests | An outside host is a constant of the adapter, resolved once, and every address it resolves to must be public | `lookup-host-allowed`, `lookup-resolver-checked`, `lookup-mixed-answer`, `lookup-private-v4`, `lookup-mapped-v6` | 035 | guarded |
| ksrc-3 | Typed address text is personal data and would show in an access log as a query string | A lookup takes its text in the body, and no refusal or error quotes it | `a_lookup_is_for_a_signed_in_person_with_a_known_question`, `an_answer_is_read_within_its_limits_or_not_at_all` | 035 | guarded |
