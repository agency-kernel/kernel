# Findings: kgread/feedback-occurrence-labels

Same columns as [lessons.md](../lessons.md). G49, from the walkthrough (row 5).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-feedback-labels-1 | A pupil's feedback cards could not name their session: report sections and event summaries copied the session's title and start, session feedback did not | Every record about a session that a list shows carries the session's title and start labels | `session_feedback.rs` `a_feedback_names_its_session`; mutation `kgread-feedback-occurrence-start` | - | enforced |
