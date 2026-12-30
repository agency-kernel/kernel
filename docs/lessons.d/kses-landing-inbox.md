# Findings: kses/landing-inbox (lanes landing reads the inboxes)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ll-inbox-1 | The landing on GitHub waited for approval tags on transport that no reviewer pushes: approvals are verdicts in the inboxes, with holds in the orchestrator's files. Switched on, it would have landed nothing, or what was held | A spare reads the very files the main one reads, and is compared with it on real data before it takes over: same branches, same order. Its public log names only what a pull request already shows | `tools/lanes-landing/selftest.py`; mutations `ll-*` | - | enforced |
| ll-inbox-2 | A reviewer took an approval back inside a sentence, and only a line that begins with the verdict was read: the commit still counted as approved | A gate reads its two answers unevenly: a yes only in its exact form, a no in any form. A no inside a sentence counts for the commit it names, so a quoted one does not stop a later approval | `tools/lanes-landing/selftest.py`; mutations `ll-refusal-aside`, `ll-refusal-quoted` | - | enforced |
