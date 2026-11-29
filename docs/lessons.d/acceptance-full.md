# Findings: feat/acceptance-full (planning step 15, acceptance tests beyond the core cut)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| acc-1 | §6 of the planning document listed acceptance tests without saying which existed: of 35 items, 11 were covered, 18 partly and 6 missing, and some cited behaviour the product does not have (a commitment end bounding a series, an extension skipping a clash) | Audit acceptance lists against the tests themselves, clause by clause, in a status file beside the list (`docs/acceptance-status.md`); write the missing tests on seeded data, and when the product disagrees mark the test `#[ignore = "gap: ..."]` with what it does instead and route it, never bend the product or the test | `docs/acceptance-status.md`; `crates/server/tests/acceptance_full.rs` (three gap tests, each failing at its stated point when run with `--ignored`) | 023 | enforced |
| acc-2 | A seeded closed day (30 November) silently changed what an extension added, and the first version of a test expected it to be added | A seed's calendar is part of every test on it: name the closed days in the test that crosses them and assert them (the extension test now expects 30 November skipped) | `t2_three_series_extended_at_once_add_only_their_missing_dates` | 021 | enforced |
| acc-3 | The planning list route and the generic records route check filter values differently: an undeclared status value is refused on one and answers an empty page on the other | A gap test asserts the other route's refusal first as its control, so it fails only on the route at fault | `t13_an_unknown_filter_value_is_refused_on_the_occurrence_list` | 024 | gap (routed) |
