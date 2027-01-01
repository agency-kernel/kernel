# Findings: krpt/training-quiz (a quiz among the training resources)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-25 | A third kind of media item has no address and has two fields of its own: on one table, every kind could fill what only another uses | A new kind says by a record rule which fields it leaves empty, and its own fields are refused on the others. A record rule that wants a text given has a `when`, so a blank one does not pass | `a_quiz_and_its_questions`; mutations `quiz-*` in `krpt-training-quiz.yaml` | 018 | enforced |
| rpr-36 | A quiz's questions were the managers' by a policy, while another branch gave coordinators every media item: a coordinator could make a quiz and nobody could let them fill it | Who writes a record beside one that others keep is the agency's word: the pack's policy names the narrowest roles, and a row of `access/offers.d/` lets an agency give it to the others | `a_quiz_and_its_questions`; mutations `quiz-questions-offered`, `quiz-questions-offered-to-staff` in `krpt-training-quiz.yaml` | 004 | enforced |
