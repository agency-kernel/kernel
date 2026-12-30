# Findings: kses/alert-remote-only (k-alert-remote-only)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| late-1 | The late alert asks who joined, and nobody joins a session held on site: each one told the tutor, the pupil and the guardian that the tutor was late. The boundary test ran on such sessions and expected it | A rule that reads who joined says it is for remote sessions; its test has the on-site twin, which stays silent | server `a_session_on_site_tells_nobody_the_tutor_is_late`; mutation `late-alert-remote-only` | - | enforced |
