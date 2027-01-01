# Findings: kconn/provider-words

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-channels-offer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| provider-words-1 | A test that failed for a wrong sender or an unreachable server said "the provider does not accept the account" and a code | A page that shows a failure shows its own words, from the one place that has them, and no guess of its own | `a_failure_is_told_in_words_of_each_language`, "a failed test says in words what to correct" | 037 | enforced |
