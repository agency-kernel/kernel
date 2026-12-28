# Findings: kses/remote-session-stage (k-remote-session-stage)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rss-1 | A remote session with a validated report was shown closed, and the screen no longer said who was absent | A stage shown over a state must not hide what readers use that state for; say for which kinds of record it applies | server `a_remote_session_keeps_its_outcome_shown`; mutations `remote-session-closed`, `remote-session-signed` | - | enforced |
| rss-2 | The corrected rule left the sessions already marked as they were: nothing derives a settled session again | A corrected mark comes with a migration for the rows the old rule wrote, own-schema agencies included | server `remote_sessions_closed_before_show_their_outcome_again` | - | enforced |
