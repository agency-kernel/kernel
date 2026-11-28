# Findings: fix/contract-v1-after-47

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| cv1-47-1 | #40 froze contract v1 with a test that drafts a report one minute after an in-person tutorial ends. #47, merged after it, settles in-person tutorials only after the overrun grace (`closes_at`), so the report did not exist yet and main went red (`occurrences.report: 404 record.not_found`). #47's checks ran on a merge ref without #40, and #40's without #47: the two never ran together before landing. | A pull request merged after a contract freeze (or any test it depends on) must pass on its merge ref with the current main: merge main into the branch, or land through the merge queue, right before merge. A test that waits for a settled occurrence advances the clock past `closes_at`, not `ends_at`. | `contract_v1_module_route_envelopes_are_unchanged_or_bumped` (`crates/server/tests/slice1.rs`) passes on a7fd6f5, fails on 526ed69 (#47) and on main before this fix, passes with it; the frozen `contracts/v1/http-modules.json` is unchanged. Enforcing "up to date with main before merge" (merge queue or branch protection) is the orchestrator's setting | | planned |
