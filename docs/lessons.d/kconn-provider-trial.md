# Findings: kconn/provider-trial

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-channels-offer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| provider-trial-1 | An email or SMS connection had no test, so it would have stayed in `testing` for ever and reached test recipients only; no test connected one through the door, they all set the state in SQL | A state only a step can end needs that step before the state goes live, and one test walks the whole way without SQL | `an_email_or_sms_connection_is_on_once_its_test_recipient_got_a_message` | 037 | enforced |
| provider-trial-2 | A refused sender was reported as `email.sender_refused`, a code the kernel does not take from an adapter: the connection stayed `on` and the page said nothing | A code one side sends and the other checks is tested against the real check, not a fake that takes any | `a_refused_sender_shows_on_the_connection` | 037 | enforced |
