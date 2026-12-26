# Findings: krpt/feedback-opens (a held lesson opens its pupil's feedback)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-21 | A record opened when a session settles was written with the session's new state: one refusal (a form not offered there, a right the agency's own policies do not give) undid the state, and the session never settled | What a state opens for others is written by a job of its own (`record.open`), which looks for it first and reads the session and the settings again; a refusal stays on that job, with its reason. The pack names the entity (`opens`), and one a session alone cannot fill, or can open twice, is refused at load | `a_held_lesson_opens_its_pupils_feedback_once`, `a_lesson_settles_whatever_refuses_its_feedback`, `a_feedback_waiting_to_open_looks_at_its_lesson_and_the_settings_again`, `an_effect_opens_only_what_a_session_alone_fills_once`; mutations of `krpt-feedback-opens.yaml` | 024 | enforced |
