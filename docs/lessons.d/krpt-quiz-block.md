# Findings: krpt/quiz-block (a quiz asked and scored on the reader's device)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-26 | A score worked out on the device could read "80%" next to a missed 80 % (79.6 rounded), and an empty answer left out would have moved the number of the right one | A result shown beside a threshold is rounded down and compared unrounded; a choice left out keeps its number | `test/unit/quiz.test.ts`, `test/e2e/quiz.spec.ts`; mutations `ui-quiz-*` in `krpt-quiz-block.yaml` | 012 | enforced |
| rpr-27 | A command anywhere on the page started the quiz again (the page's record is empty while it is read again), a refused record read "no questions", and a share bound to an entry nothing else used fell back to the default without a word | What a reader is in the middle of outlives a re-read of its page, a binding prop is added to the compiler's `used` list, and "empty" is said only once everything it hangs on has been read | `test/unit/quiz.test.ts`, `test/e2e/quiz.spec.ts`; mutations `ui-quiz-kept-while-read`, `-record-refused`, `-share-entry`, `-left-out` | 012 | enforced |
