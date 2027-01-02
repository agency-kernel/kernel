# Findings: the onboarding steps and the phone of a person (k-people-rules-2)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| people-steps-1 | The people lists knew how many onboarding steps were done, not which, so staff could not ask who has had no information meeting | A date that is a step can be filtered on by itself, done or not | `people_filter_on_the_onboarding_steps_left`; mutation `kppl-steps-filter` | 032 | enforced |
| people-steps-2 | Any text was stored as a person's phone | A field that is dialled has the `phone` format | `a_persons_phone_is_a_number`; mutations `kppl-phone-*` | - | enforced |
