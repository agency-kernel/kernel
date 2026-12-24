# Findings of krpt/employer-directory

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| krpt-answers-1 | An employer the agency had retired could still be given to a new person: the profile's lists came before sources and named none. A club's sport was the same | A field that takes an item of an agency's list refuses a retired one, by `source.live` or by a record rule on the item's status: it stays on who holds it and goes to nobody else. Not yet so: the levels, subjects and specialties of a session and of a series | `an_added_item_is_offered_and_a_retired_one_is_not`, `a_retired_sport_goes_to_no_other_club`; mutations `retired-employer`, `retired-sport` | 035 | enforced |
