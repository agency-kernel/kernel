# Findings: ksrc/session-date

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "lists".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-sd-1 | Reports showed their session's date but no list could filter on it: the date is a stored label, and a label never filters (its mask is per reader). | A value of a related record that a list filters on is a lookup, held to the reader's view of that record, beside the label that shows it. | crates/server/tests/reports.rs `lists_are_filtered_by_the_day_of_their_session` | 004 | enforced |
