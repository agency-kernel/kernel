# Findings: kgap/bundle-3

Same columns as [lessons.md](../lessons.md). Lane K-GAP, G-PCB-19: read-model counts (`crates/manifest`, `crates/kernel`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bundle-3-1 | A session's participant count read its participation rows, made when someone joins, so every planned session read 0 though it names its provider and pupil | Who a record expects is a distinct count (`distinct: { of, with }`): the counted rows' person field together with the record's own person fields, each person once, the rows under the reader's view | `crates/server/tests/planning_server.rs` occurrence_details_organisers_and_delivery_mode; mutation `kgap-distinct-count-own-people`; load refusals in `a_distinct_count_reads_visible_uuids_only` | - | enforced |
