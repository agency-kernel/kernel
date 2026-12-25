# Findings: krpt/feedback-form (the pupil's short feedback)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-17 | Changing what a feedback asks would have changed the drafts already started, and closed or opened answers under them | A form written by its person is stamped by the server from the agency's setting (`create.from_settings`), never sent; what it asks, where it is offered and which answers it holds follow the stamp | `new_feedback_takes_the_agencys_form_and_keeps_it`; mutations `feedback-form-*` | 004 | enforced |
