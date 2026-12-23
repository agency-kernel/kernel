# Findings: kmsg/recipients-4

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 2 (k-notify-recipients), part 4 of 5.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-notify-recipients-8 | A link in a message is trusted because the agency sent it | Links start with the platform's own https address, with no user info, query, fragment or escape; without one the message is not sent | kernel `messaging::links`, a_message_with_a_link_is_not_sent_without_the_apps_address; mutations kmsg-link-apps-address, -link-own-page, -link-needed, -link-plain-names | 010 | enforced |
| kmsg-notify-recipients-10 | The link was put on the message for the adapter only, so the app's inbox showed the raw variable | What is filled in when a message is sent is filled in the same way when the inbox shows it, by one function; a new kind of variable has a test that reads the inbox | kernel a_staff_copy_has_its_own_link; mutation kmsg-link-in-inbox | 010 | enforced |
