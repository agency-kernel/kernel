# Findings: lane K-DS (kds/settings-words)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-sw-1 | About 60 agency settings hold several values, and each was drawn as a one-choice menu showing its first option, whatever was stored; a choice would have been refused | A setting's type picks its control: a list is boxes to tick, sent whole and in its order | `test/e2e/settings.spec.ts` "EVERY CHOSEN VALUE IS TICKED", "THE LIST IS SENT WHOLE" | 012 | enforced |
| kds-sw-2 | The choices of most settings showed as codes (`in_person`) | A value offered in the settings has words in every core language, sent with the settings only | `test/unit/settings-words.test.ts` "A CHOICE HAS ITS WORDS", "NO OTHER PAGE CARRIES THE WORDS" | 012 | enforced |
