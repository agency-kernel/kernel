# Contract vnext

Frozen by the merge queue from v77 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Self sign-up routes (f-self-signup). `POST /v1/sign-up` takes the identity provider's token and `X-Tenant`, with the
  requester's own fields of the pack's sign-up table (`name`, `message`), and answers `{ "id" }`: the request waits for a coordinator.
  An agency that does not take sign-ups (config `identity.self_signup`, off by default) answers like one that does
  not exist: 403 `identity.not_member`. New refusals: 403 `identity.signup_email_unverified` (the provider marks no
  verified email), 409 `identity.signup_pending` (the subject has an open request there).
- `POST /v1/signups/{id}/approve` with `{ "actor_id" }`: a coordinator approves an open request for a person of their
  reach (the same rule as an invitation: `identity.invitee_out_of_scope`); the requester signs in as that person from
  then on. 409 `identity.signup_not_pending` once approved or declined. Declining is the pack's `decline` command on the
  generic command route.

## Who must follow

Nobody. The entity and the routes are new; nothing existing changes. A client that offers sign-up posts the first
route after the provider's sign-in and shows that the request waits; a coordinator's screen lists `signup` records and
posts the second.
