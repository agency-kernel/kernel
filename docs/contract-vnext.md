# Contract vnext

Frozen by the merge queue from v253 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/sign-in/invitations/{id}?round=2`, with `X-Tenant` and no token, answers `{ "from", "roles", "expires_at" }`: the
  name of the unit that invites, the invitee's role codes there (`option.membership.role.*`; may be empty) and the end.
  Without `round` it means round 1. `from` is the unit's name as
  staff typed it: show it as text, never as markup.
- Reason `identity.invitation_unusable` (404): the one answer for a link that would not sign its invitee in.
- `Kernel::shown_invitation(tenant, invitation, round)`.

## Who must follow

The app's page `page.invitation` (arguments `id`, `agency`, `round`): it shows this, then leads to the sign-in, which
redeems the invitation as before. Nobody else.
