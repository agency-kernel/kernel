# Findings: kconn/email-sendgrid, Twilio part

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-sms-twilio: two answers of Twilio read wrongly, found in the review of part 2. Mutations in
`tests/mutations.d/adapter-sms.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| sms-8 | Every refusal without a meaning of its own dropped the message: a full queue, which passes, and an account that is not there, which stops every message while the connection looks fine | A refusal drops the message only when it is about the message; one about the moment waits, as does one that does not say why (cut, or a proxy's page), one about the account marks the connection; a code never turns "may have left" into "did not leave" | `each_answer`; mutations `sms-twilio-queue-full`, `sms-twilio-no-account`, `sms-twilio-says-not-why`, `sms-twilio-code-on-server-error` | 010 | enforced |
| sms-9 | One time limit for the whole exchange: a connection that never opened counted as "may have arrived", and an SMS that never left was given up (email-7, for Twilio) | Twilio sends with `adapter_channels::http` too, which holds the two limits, no redirects and what a missing answer means | `a_connection_that_hangs_sent_nothing`; mutations `channel-http-hung-connect`, `channel-http-time-limit` | 010 | enforced |
