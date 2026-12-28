# Findings: kses/guest-contacts (k-event-guests, a note of its review)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| guest-contacts-1 | The phone, e-mail and guardian of an event's guest could be added by an agency to the filters of the guests' list | A person's contact details in an entity that is no person's record are declared `access.sensitive` | kernel `the_contacts_of_a_guest_are_no_filter`; mutation `guest-contacts-sensitive` | 039 | enforced |
| guest-contacts-2 | The filter of the migration that reopened remote sessions had a test and no mutation | A one-off change of data has a mutation on its filter, like a rule in code | server `remote_sessions_closed_before_show_their_outcome_again`; mutation `remote-closed-migration-mode` | - | enforced |
