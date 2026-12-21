# Findings: kmod/matching-status

Same columns as [lessons.md](../lessons.md). The matching status of the matching page (ADR 022).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-matching-status-1 | A matching status counted from rows the caller cannot see would tell a coordinator that a hidden person is already paired | The status counts only the caller's own lists (live outcomes, ledger rows, each a typed filter in the caller's view); another tenant or a same-tenant caller who reads neither sees no pair and no place | `crates/server/tests/matching.rs` `the_matching_status_counts_what_the_caller_sees` (remote, tutor, other) | 022 | enforced |
| kmod-matching-status-2 | Review rev5 MUST 1: a caller who reads the ledger but not every pair got "2 left, unassigned" where an accept allows only 1 | On a ledger side what is left is `min(places - held, remaining)`, the status derived from what is left | same test (the remote coordinator), unit test `grades_follow_places` | 022 | enforced |
| kmod-matching-status-3 | A side's places, a ledger field or a live constraint reading a request would only fail at run time | `holds:` is checked at load: party fields uuid and filterable on the outcome and the proposal, places >= 1 or an int ledger field, live constraints literal-only | `crates/manifest/src/tests.rs` `matcher_holds_refusals_at_load` | 022 | enforced |
