| ID | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| conn-60 | (review) The dispatcher serves one agency after the other and a round had no end of its own: one agency's silent mail server held up every other agency's messages, sign-in codes among them, for two minutes a pass | A round that serves agencies in turn has a time limit for each; what it did not start is given back with the attempt not counted | `a_provider_that_hangs_ends_its_agencys_round`; mutations `round-limit-ends`, `round-limit-moves-on` | 037 | enforced for the outbox |
