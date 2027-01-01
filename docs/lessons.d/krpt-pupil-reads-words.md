# Findings: lane K-RPT (krpt/pupil-reads-words)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| krpt-prw-1 | A new setting and the rule that every choice has words landed one after the other, each green alone: main was red, and no run had seen the two together | A setting with a list of choices brings the words of each, in every core language, in its own branch | `test/unit/settings-words.test.ts` "A CHOICE HAS ITS WORDS"; mutation `pupil-reads-words` | 012 | enforced |
