# Findings: krpt/report-asked and the branches on it (row k-report-rules, when a session's report opens)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-9 | The tutor was asked for a report by the session's state alone, so a remote meeting, which has none, asked for one, and a tutor recorded absent was asked twice | A message about a record is sent when the record's own mark is set, never on a state that usually makes it | `a_tutor_is_asked_only_for_a_report_that_opened`, `a_tutor_is_asked_once_whoever_is_recorded_absent`; mutations `report-asked-only-where-open`, `report-asked-when-it-opens`, `report-opened-is-kept` | 024 | enforced |
