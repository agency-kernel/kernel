# Contract vnext

Frozen by the merge queue from v249 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `POST /v1/people/{id}/invite` with `{ "email", "org_unit_id", "membership"?, "kind"?, "valid_hours" }` answers
  `{ "record" }`, the invitation: the role (`membership`: `role`, and `scope`, `children`, `groups`, `areas`), the
  record's user id, the invitation and its message in one unit of work, each under the caller's own rights. `email` is
  the record's address as the caller was shown it: the invitation goes to the record's address, and only while the two are
  the same (letter case aside). Any other key is refused. A role the person holds there already stays as it is, whatever else
  `membership` says.
- `Kernel::invite_person(ctx, entity, id, &PersonInvite)`.
- Reasons `identity.invitation_open`, `identity.invitee_no_email` and `identity.invitee_email_changed` (409).

## Who must follow

The page that invites a person from their record calls it instead of writing the role, the user id and the invitation
one by one. It shows the address, the inviter confirms it, and the page sends the one it showed; on
`identity.invitee_email_changed` it shows the new one and asks again, never sending it by itself. On `identity.invitation_open` it offers `resend`, and
`withdraw` for an invitation that went to a wrong address (`resend` writes to the address it was made with). One made
above the caller's unit is for its own staff to send again. Nobody else.
