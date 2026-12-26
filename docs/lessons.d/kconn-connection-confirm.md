# Findings: kconn/connection-confirm

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Asked for by the review of c-email-hubspot (ADR 037). Mutations in `tests/mutations.d/kconn-connection-confirm.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| conn-4 | A provider that follows who opens an email would have been switched on with only a help text to say so | What an admin must know before using a provider is a declared confirmation: its words in every language, refused without a yes, and the yes in the trail | `a_provider_that_asks_for_a_yes_is_not_used_without_it` | 037 | review |
