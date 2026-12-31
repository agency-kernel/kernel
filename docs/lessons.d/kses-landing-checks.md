# Findings: kses/landing-checks (approve only a green port)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ll-checks-1 | The landing on GitHub approved a port the moment it opened its pull request: a red one would have cost the merge queue a batch and its halves | A port gets its approval tag only when its pull request's checks are green (none yet is not green), never again for a commit the queue refused or a pull request someone closed; at most `max_open` use the runners | `tools/lanes-landing/selftest.py`; mutations `ll-*` | - | enforced |
| ll-checks-2 | The one bad check value the tests knew was `failure`, and the stand-in for GitHub always answered with the very commit the run had fetched: a list of bad values, or green checks of a later commit, would have passed unseen. A draft was read as no pull request and pushed again each round | A gate on an outside answer is tested with every value that is not a yes, and with an answer that is newer than what the run read. A state the gate leaves out (a draft) is an outcome of its own, never "none" | `tools/lanes-landing/selftest.py`; mutations `ll-checks-only-failure`, `ll-checks-of-the-port`, `ll-draft-held`, `ll-draft-seen`, `ll-unknown-head` | - | enforced |
