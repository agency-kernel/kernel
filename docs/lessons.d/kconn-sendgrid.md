# Findings: kconn/email-sendgrid

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-email-sendgrid: the SendGrid adapter (`crates/adapter-email-sendgrid`). Mutations in
`tests/mutations.d/adapter-email.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| email-5 | A mail service counts opens and rewrites links by its account's settings, so a parent or a pupil is followed without anyone here choosing it | Every request switches following off by itself; the account's settings are not relied on | `one_request_to_one_person_that_follows_nobody`; mutation `email-sendgrid-tracking` | 010 | enforced |
| email-7 | An HTTP adapter had one time limit for the whole exchange, so a connection that never opened counted as "may have arrived", and an email that never left was given up | Two limits, a shorter one for the connection, past which nothing left, in one place for every adapter over HTTP (`adapter_channels::http`) | `a_connection_that_hangs_sent_nothing`; mutations `channel-http-hung-connect`, `channel-http-time-limit` | 010 | enforced |
| email-8 | A refusal that could not be read (cut, too long, a proxy's page) was taken for "this message is refused", which drops it | Only a refusal that says it is about the message drops it; one that does not say why waits | `each_answer`; mutations `email-sendgrid-says-not-why`, `email-sendgrid-no-field-waits`, `email-sendgrid-one-field` | 010 | enforced |
| email-9 | "Another provider is not asked" was checked, "another account at the same provider" was not: it truthfully never saw the message, and it would have gone out again (rev8 on kconn/resend) | An adapter whose answer depends on the account says that it cannot tell; the contract of `Service::find` and ADR 007 say so | `another_line_cannot_tell_of_a_message` | 007 | enforced |
