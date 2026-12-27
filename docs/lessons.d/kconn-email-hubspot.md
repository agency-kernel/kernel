# Findings: kconn/email-hubspot

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-email-hubspot. Mutations in `tests/mutations.d/adapter-email.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| email-6 | A provider that writes emails from its own templates puts our text in its page: sent as it is, a value of a record would be markup there | Text given to a provider's template cannot be markup in the text of a page: the body is escaped, and a subject loses `<` and `>`. It keeps its quotes, so a template must not put it inside an attribute | `one_request_to_one_person_with_the_packs_words_in_the_agencys_template`; mutations `email-hubspot-escaped`, `email-hubspot-subject` | - | enforced |
| email-10 | A success answer that carries a result was read by the failures known at the time: a cancelled email counted as sent, and a result nobody knew dropped the message | An answer is taken for sent, or for "this message is refused", only by a word known to mean it; any other is an unknown result | `each_answer`; mutations `email-hubspot-cancelled`, `email-hubspot-new-result` | 010 | enforced |
