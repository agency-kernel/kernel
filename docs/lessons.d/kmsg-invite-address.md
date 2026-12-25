# Findings: kmsg/invite-address

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row f-invites-email, part 1.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-address-1 | An invited person has no contact point, so no message could reach them; copying the address into the outbox would keep it after it is corrected or erased | A step's `address` is read from its record when the message is sent, and stored nowhere | `an_invited_person_is_written_to_at_the_invitations_address`; mutation kmsg-address-opted-out | 006 | enforced |
| kmsg-address-2 | An invited person cannot view the invitation, so the check that a message's reader sees its record would refuse every invitation | Only a step with an `address` skips that check, and it reaches one person of the record: no set, no guardian, no internal address, no inbox | same test; `an_address_step_never_writes_to_an_inbox`; manifest `a_records_own_address_reaches_its_one_person`; mutations kmsg-address-unseen, -inbox, -one-person, -internal, -format | 006 | enforced |
