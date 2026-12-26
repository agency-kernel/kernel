# Findings: kconn/connection-confirm

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Asked for by the review of c-email-hubspot (ADR 037). Mutations in `tests/mutations.d/kconn-connection-confirm.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| conn-4 | A provider that follows who opens an email would have been switched on with only a help text to say so | What an admin must know before using a provider is a declared confirmation: its words in every language, refused without a yes, and the yes in the trail | `a_provider_that_asks_for_a_yes_is_not_used_without_it` | 037 | review |
| conn-5 | The yes was asked at the write only: a provider that gains a confirmation later would have gone on being used without one | A condition on using something is read where it is used, not only where it is written; one rule for every reader (adapters, agency, operators) | `a_connection_from_before_the_confirmation_is_off_until_the_yes`; mutations `connection-confirm-read-as-off`, `connection-confirm-operators-too` | 037 | enforced |
| conn-6 | The trail kept `true` and not the words, which a later version of the pack may change | A yes is stored with the words it was said to | mutation `connection-confirm-words-kept` | 037 | enforced |
| conn-7 | A state computed on read (off for want of a yes) skipped the clean-up that ran only on the step from on to off, so messages held before it could still be sent | Clean-up follows the state a write leaves or finds, not the step between two; a rule that changes a state on read is tried against each side effect of that state | `a_connection_off_for_want_of_a_yes_never_sends_what_it_held`; mutation `connection-confirm-held-settled` | 037 | enforced |
