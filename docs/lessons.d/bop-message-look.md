# Findings: bo-message-look

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| bop-mail-1 | A logo in an email is usually fetched from a server, which tells the sender who opened the message and when | A message carries its pictures and names no outside address | adapter-channels an_email_has_the_agencys_look; mutation bop-mail-logo-inside | 012 | enforced |
| bop-mail-2 | An agency's name, line and colour stand in the HTML of a message | Whatever an agency types is text in a message: escaped, or checked to be a colour | the same test; mutations bop-mail-footer-no-markup, -name-no-markup, -a-colour-only | 012 | enforced |
| bop-mail-3 | The look was read before each send with no time limit: a database that hangs on a logo held the message, and past its lease another dispatcher could send it twice | What only dresses a message is waited for a declared time, far under the lease, then left out | server `sms` an_email_takes_what_every_mailbox_shows_and_leaves_in_time; mutation bop-mail-never-late | 010 | enforced |
| bop-mail-4 | The test built its own email channel, so the server could have been wired without the look | A test of a channel sends through the one the server builds (`AppState::email`) | server `sms` | 010 | enforced |
