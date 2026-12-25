# Contract vnext

Frozen by the merge queue from v208 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Added (ADR 045, the signed-in person's own push devices), nothing removed or changed:

- `GET /v1/me/devices`: the caller's devices, seen last first, as `[{ device, platform, seen_at }]`. Never a token.
- `PUT /v1/me/devices/{device}` with `{ token, platform }` (`ios`, `android` or `web`): registers or refreshes the
  caller's device and answers the list. A token or device id another person of the tenant holds moves to the caller.
- `DELETE /v1/me/devices/{device}`: removes the caller's device (sign-out) and answers the list.
- Reason `push.not_enabled` (409): the pack declares no `push` channel (every `/v1/me/devices` route).
- Reason `push.device_taken` (409): the device id is a contact point on another channel; the app makes a new id.

## Who must follow

Nobody has to change. The installable app (row f-phone-app) calls `PUT` after sign-in and at each start, and
`DELETE` at sign-out, once it gets a push token.
