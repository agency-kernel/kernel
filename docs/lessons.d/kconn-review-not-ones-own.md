# Findings: kconn/review-not-ones-own

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-review-own-through-colleague (ADR 032). Mutations in `tests/mutations.d/kmod-onboarding.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kconn-review-1 | A coordinator with a record of their own could not review it, but could while acting for a colleague: "is it their own" was asked as "their own, and acting for nobody", which fits an acceptance and not a review | Two questions, two checks: "by oneself" asks that the caller acts for nobody; "not about oneself" refuses the record of the caller and of whom they act for | `nobody_reviews_their_own_record_through_a_colleague`; mutations `onboarding-review-of-ones-own-through-a-colleague`, `onboarding-review-of-the-colleagues-own`, `onboarding-review-of-anyone-else` | 032 | review |
