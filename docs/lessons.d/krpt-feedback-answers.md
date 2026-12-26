# Findings: krpt/feedback-answers (the pupil's three answers on the short form)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-20 | New answers were added to the form they do not belong to, and one rule over all of them would have kept a record that already held some from giving up a single one | An answer a form does not take is refused by a rule of its own, on that answer only: what a record already holds stays and is taken out one at a time | `a_pupil_answers_from_the_agencys_lists`; mutations `feedback-full-form-without-*` | 004 | enforced |
