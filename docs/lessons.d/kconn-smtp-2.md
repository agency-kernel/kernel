# Findings: kconn/smtp-2

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-email-smtp part 2: the SMTP adapter (`crates/adapter-email-smtp`). Mutations in
`tests/mutations.d/adapter-email.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| email-3 | A tenant's host name can be public when it is saved and answer with a private address when it is used | Resolve, check every address, connect to exactly those; one private address refuses the whole name | `a_private_address_or_another_port_is_never_reached`; mutations `email-smtp-private-answer`, `email-smtp-private-name`, `email-smtp-ports` | 037 | enforced |
| email-4 | A library's "send" gives one error for a message that never left and for one whose answer was lost | Send step by step: up to the message nothing left; from its first byte on, only a clear no means that | `each_answer`; mutations `email-smtp-lost-answer`, `email-smtp-late-answer` | 010 | enforced |
| email-7 | The adapter took its rule for private addresses from its caller: the test passed a weaker one, so no real range was ever tried | A wall is called where it stands, never passed in; test hooks are test-only code, and the test runs the real rule on every range | `a_private_address_or_another_port_is_never_reached` | 037 | enforced |
| email-8 | The only bad certificate tried had the wrong name, so a check of the name alone would have passed | Try each half of a check alone: the right name from an unknown issuer, and the wrong name from a known one | `no_password_without_tls_to_the_server_named`; mutation `email-smtp-unknown-certificate` | 037 | enforced |
