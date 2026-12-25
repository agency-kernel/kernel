# Findings: kgap/person-site-region

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-people-list-fields (G-PCW-18, part 1).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-person-site-region-1 | The people lists could not filter on a field of a related record, their school's region (`site_profile.region`): no column of `individual` held it. | A related record's field a list filters by is a read-model lookup (`by`/`on`/`field`), listed in `list.filter`: it filters with its column's operators and reads under the reader's own view of the related rows, so a reader who may not see them finds nobody through them. | `crates/server/tests/people.rs` `people_filter_on_their_school_s_region` (SITE REGION: …) | - | enforced |
