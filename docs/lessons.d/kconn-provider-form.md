# Findings: kconn/provider-form

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-channels-offer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| provider-form-1 | The server asked for a provider's settings and its confirmation; the page drew neither, so every provider with a setting ended in "this page cannot set yet" and none could be used | A page draws what the declaration asks; a declaration without a name in every language stops the start | `a_provider_has_one_declared_kind_and_reads_only_tenant_secret_keys` (`provider-form-named`), `a_setting_or_a_confirmation_without_its_words_in_one_language_stops_the_start` (`provider-form-every-language`), console `connections.spec.ts` | 037 | enforced |
| provider-form-2 | The first form stood in the table's last column: its tests were green while the words to say yes to ran past the edge of the card | Words somebody agrees to are measured on a phone's width, not only looked for in the page | `connections.spec.ts` "a new provider" (`provider-form-read-whole`) | 037 | enforced |
| provider-form-3 | A required tick box nobody touched was not sent, so an agency that had to answer no could not save the form | A form starts a required yes-or-no at no and sends it; a test leaves each kind of input as it is once | console `connections.spec.ts` (`provider-form-box-left`) | 037 | enforced |
