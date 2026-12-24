# Findings: kmsg/session-planned

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 5 (f-messages-session), part 2.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-planned-1 | A year's series would announce every session one by one | A planned session is announced once to its pupil, their guardians and its tutor; a session of a series, a past one or a meeting is not | kernel a_planned_session_tells_the_pupil_the_family_and_the_tutor; mutations kmsg-planned-not-series, -family | 008 | enforced |
