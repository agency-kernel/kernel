# Findings: kvid/k-call-attendance

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kca-1 | `POST /v1/bookings/{id}/attendance` was mounted and in `routes.yaml`, but not in the UI spike's `calls.yaml`, so no page could record that someone came to a meeting and no tutor file could be completed (G-PCW-67). Its first labels also gave a remedy the platform refuses ("complete the right one by hand": a meeting step is never ticked), left a cancelled meeting's refusal as a bare code, and named the picked person where the record searched is the booker's (pre-review). | A route a page is meant to post to is declared in `fixtures/core/calls.yaml` with the inputs the routes manifest lists for it (same names, types and required ones), its refusals about an input placed on it, and words in every locale for its label and for every refusal its handler gives: the pack's own words where the pack has them, and words true to what the handler checked. | Unit `route-form` "staff can record that someone came to a meeting (G-PCW-67)". Mutations `kca-attendance-declared`, `kca-attendance-sends-its-inputs`, `kca-attendance-refusals-have-words`, `kca-attendance-refusal-at-the-person`. | - | new |
