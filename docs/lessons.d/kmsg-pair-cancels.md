# Findings: kmsg/pair-cancels (a tutor who cancels too often)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mcancel-1 | An alert about a pair's cancelled sessions counted staff who cancel for a closed day as if the tutor gave up | An alert about somebody counts what they did themselves, by who ran the command in the history; whoever acts for them is somebody else, and what is counted is shown on no record | `crates/server/tests/pair_cancels.rs`; mutations `kmsg-cancels-*` | 008 | enforced |
| mcancel-2 | The alert compared who cancelled with the session's own tutor, and forgot a cancelled session once it was archived: another tutor's cancels told the pair's, and archiving hid one or told twice | Whose act counts is the person the alert is about, read on the record it is counted for; a record put away since keeps what its history says of it | `an_archived_session_and_another_tutors_change_nothing`; mutations `kmsg-cancels-pair-tutor`, `kmsg-cancels-put-away*` | 008 | enforced |
| mcancel-3 | Two kernel checks were red in a pushed branch: only the library's tests had been run | Before a push, `cargo test -p kernel` whole, its `tests/` folder included | `config_keys_are_declared_and_consumed`, `automation_code_has_no_numeric_limits` | - | enforced |
