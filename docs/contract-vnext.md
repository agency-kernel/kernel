# Contract vnext

Frozen by the merge queue from v262 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Row k-call-guests part 2, guest links to a session's call (owner decision FF). Four routes are added, none changed:

- `POST /v1/occurrences/{id}/guest-links`: an organiser of the session makes a guest link, while the agency has
  `video.guests.enabled` on. The answer (`no-store`) is `{id, link, expires_at}`; `link` is `<id>.<secret>`, given
  only here.
- `GET /v1/occurrences/{id}/guest-links`: the session's links, newest first, for an organiser:
  `{items: [{id, created_by, created_at, expires_at, revoked_at, joins}]}`. No secret and no hash.
- `POST /v1/occurrences/{id}/guest-links/{link}/revoke`: an organiser revokes one link; `{revoked: true}`.
- `POST /v1/guest-join` (new section `guest`: no token): body `{tenant, link}`. Before the window it answers
  `{opens_at}`; inside it, `{room: {service, url, token, guest: true, expires_at, reconnect}, until}`. Every refusal
  is `record.not_found` (404); too many joins are `edge.rate_limited` with `class: guest`.

## Who must follow

The page that makes and revokes links, and the guest's join screen (the next part of the row). Nothing else changes:
existing clients call none of these routes.
