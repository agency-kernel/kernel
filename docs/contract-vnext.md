# Contract vnext

Frozen by the merge queue from v220 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `POST /v1/sign-in/invitations/{id}/redeem` takes an optional body `{ "round": <int> }`, the round in the link opened;
  none means 1, as before. New reason `identity.invitation_replaced` (409): the invitation was sent again since.
- The tutoring pack's invitation gains `kind` (on create), `round` and `valid_hours`, and the command `resend`.
- The app needs a page `page.invitation` that a signed-out person can open: arguments `id`, `agency` and `round`.
- The invitation templates give `activation_link` as a link and `valid_hours` in place of `valid_days` and `first_name`.
- `Notify.while_in` (optional, only with `address`): the states the record must still be in when the message is sent. New
  reason `messaging.no_longer_due` (409). A step with `address` loads on the channel `email` only.
- `Notify.until` (optional, only with `address`): the timestamp of the record after which the message is refused with
  `messaging.no_longer_due`.

## Who must follow

The app: it needs the page `page.invitation` before staff send invitations by message.
