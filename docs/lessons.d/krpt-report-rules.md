# Findings: krpt/report-asked and the branches on it (row k-report-rules, when a session's report opens)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-9 | The tutor was asked for a report by the session's state alone, so a remote meeting, which has none, asked for one, and a tutor recorded absent was asked twice | A message about a record is sent when the record's own mark is set, never on a state that usually makes it | `a_tutor_is_asked_only_for_a_report_that_opened`, `a_tutor_is_asked_once_whoever_is_recorded_absent`; mutations `report-asked-only-where-open`, `report-asked-when-it-opens`, `report-opened-is-kept` | 024 | enforced |
| rpr-1 | When a report opens was written in the pack, so an agency that wants it earlier needed a pack of its own | An effect of a derived state may follow the agency's lists (`states_key`); the blueprint still names every state that may be listed, so a setting never adds one | `crates/server/tests/report_rules.rs`; mutations `report-opens-in-listed-states`, `report-opens-in-on-site`, `report-opens-in-remote`, `report-opens-in-meeting`, `report-opens-in-remote-meeting`, `report-opens-for-remote-tutorial` | 024 | enforced |
| rpr-3 | A misspelt key in an effect's condition would leave it silently off | What a setting switches is checked when the pack loads: the key exists, is a list and may hold the value | `an_effect_follows_only_a_list_that_may_ask_for_it`; mutation `report-effect-key-checked` | 024 | enforced |
