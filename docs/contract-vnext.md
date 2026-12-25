# Contract vnext

Frozen by the merge queue from v201 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Setting type `message_set` (declares `max`); the tenant setting `messaging.off` (default none, at most 200) and an optional
  `required` on a template of `messaging.yaml`. Reasons `messaging.template_unknown`, `always_sent` (422), `switched_off` (409).
  `GET /v1/config/messages` gives `required` and `off` per template.
- `Notify.address` (optional): the step sends to the address in this `format: email` field of its own record, read when
  the message is sent. Existing steps are unchanged.

## Who must follow

- No pack has to change: an agency that sets nothing sends as before.
