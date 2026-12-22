# Findings: kgap/bundle-6

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (f-people-kernel): G-PCC-PW1 profile columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bundle-6-1 | A lookup's `field` was always read as text, so a number from a 1:1 profile (a school's rooms) sorted "10" before "9", read as "9", and a range compared text | A lookup reads its field's own type (int, decimal, bool, date, uuid); the display and a timestamp field read as text (RFC 3339 in UTC, G130), and the filter operators follow the type | `lookup_filter.rs` a_lookup_sorts_and_filters_as_its_fields_type; mutation kgap-lookup-keeps-its-type | - | enforced |
