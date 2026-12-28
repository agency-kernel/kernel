# Findings: kresp/k-user-prefs-follow

Same columns as [lessons.md](../lessons.md). Lane K-RESP, k-user-prefs: the DONE test, a second browser of the same person and another person's.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-user-prefs-follow-1 | k-user-prefs said "DONE when a second browser shows the same choices; another person does not", and no test opened a second browser: each choice was tested alone, on one device | A row's DONE text that names a whole journey gets one test of that journey: a person chooses look, list view and a filter kept as their view in one browser; a second browser of theirs shows all three, another person's none, at 375, 768 and 1440 px. Filters follow as saved views, never as preferences (crates/kernel/src/user_prefs.rs) | `test/e2e/user-prefs-follow.spec.ts` (the client, the server mocked per person); the server keeps people apart in `crates/server/tests/user_prefs.rs` (`prefs_are_the_owners_only`) and `crates/server/tests/records.rs` (a personal view is not another user's); mutation `kresp-upf-views-read` | none | done |
| kresp-k-user-prefs-follow-2 | Pre-review: the test said "by keyboard" and chose the view with `selectOption`, which presses no key; a picker no key could reach or change still passed | A keyboard check reaches the control with Tab and changes it with keys only, and asserts the focus on the way | the same spec ("TAB REACHES THE SAVED VIEWS", "THE KEYBOARD CHOOSES HER VIEW"), shown to fail with the picker out of the tab order and with its keys refused | none | done |
