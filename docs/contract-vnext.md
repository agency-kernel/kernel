# Contract vnext

Frozen by the merge queue from v146 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A role can end (k-access-end): memberships gain `ends_at` (timestamp, null: no end). From that time on the role
  gives no right: the principal, sign-in, reach, a pair's eligibility and the guardians a message reaches read
  live rows only, at the kernel clock, with the token the person already holds. A person whose roles have all ended
  gets `identity.not_member`.
- `POST /v1/memberships/{id}/end` (body `{}`) answers `{ "record" }` with `ends_at` set to now. For a writer who
  could grant the row and reaches it; never one's own role (403 `membership.self_grant`). New refusals 409
  `membership.ended` (already ended) and 409 `membership.last_admin` (the agency's last lasting tenant-wide admin: an admin whose role is set to end does not count).

## Who must follow

Nobody has to. A client listing memberships may show `ends_at` and offer the end action to coordinators. A role is
no longer taken away by deleting its row.
