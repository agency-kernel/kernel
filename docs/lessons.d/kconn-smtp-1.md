# Findings: kconn/smtp-1

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-email-smtp part 1: the email gate (`crates/adapter-channels/src/email`). Mutations in
`tests/mutations.d/adapter-email.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| email-1 | The conformance suite passes an adapter that refuses its sample address: the rules of an accepted message are skipped without a word | Run it with an address the adapter takes (`check_to`), and assert that a message arrived | `email::tests::the_gate_conforms` | 010 | enforced |
| email-2 | A name with a line break in it ends its header and starts another one, a hidden recipient for example | Every header value is one line; an address with more in it is refused, not cleaned up | `a_value_of_a_record_is_never_markup_or_a_header`, `one_plain_address_and_nothing_else`; mutations `email-sender-name-line`, `email-subject-line`, `email-one-address` | 010 | enforced |
