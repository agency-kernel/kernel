# Findings: kconn/sms-2

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-sms-twilio part 2: Twilio's requests and answers (`crates/adapter-sms-twilio`). Mutations in
`tests/mutations.d/adapter-sms.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| sms-3 | A server error or a cut connection reads like "try again", but the provider may already have the message | Only an answer that says so means "nothing left"; anything unclear is asked again, not sent again | `each_answer`, `no_server_is_not_reached_and_a_cut_connection_is_no_answer`; mutations `channel-http-server-error`, `channel-http-lost-answer` | 010 | enforced |
| sms-4 | The dispatcher sends a row again when a worker dies during the send, and relies on the provider to drop the repeat. Twilio takes no key for that, so one SMS can go twice | A provider without such a key needs the row treated as "unknown", not "to send" | none yet: a change in `messaging/dispatch.rs`, needed before Twilio is on offer | 010 | open |
