# Contract vnext

Frozen by the merge queue from v111 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New route `GET /v1/sign-up` (action view, entity signup, detail): the sign-up screen's read for a person signed in
  at the identity provider who is not a member (k-signup-screen part B). It takes the provider's token and
  `X-Tenant`, with the same attempt windows as `POST /v1/sign-up`. It answers `{ "terms_version": "<text>",
  "open_request": "<uuid>" | null }` (the caller's own open request), and refuses like the request: `identity.not_member`
  where the agency takes no sign-ups or does not exist, `identity.already_linked` for a linked person,
  `auth.idp_unavailable` in dev-token builds.

## Who must follow

Nobody has to. It is a new read and changes nothing existing. The app's sign-up screen (k-signup-screen part A) reads it.
