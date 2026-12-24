# Findings of krpt/employer-directory

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| krpt-answers-1 | An employer the agency had retired could still be given to a new person: the profile's lists came before sources and named none | A field that takes an item of an agency's list declares `source.live`, so a retired one stays on who holds it and goes to nobody else | `an_added_item_is_offered_and_a_retired_one_is_not`; mutation `retired-employer` | 035 | enforced |
