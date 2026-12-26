# Contract vnext

Frozen by the merge queue from v209 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Popularity of slots: `GET /v1/programmes/{id}/slot-popularity` answers `{ slots: [{ weekday, start_minute, end_minute,
  time_zone, rates }], truncated }`: each weekly slot of the programme once, with a rate from 1 (least) to 4 (most) for
  each side of a session (`rates.provider`, `rates.beneficiary`), null when nobody of that side is counted. Each reader's
  rates count only the people they see. 404 for a programme the caller does not see; 403
  `programme.popularity_not_allowed` for a role that `programme.popularity_roles` does not list.
- Sessions: a list filters by `programme_id`.

## Who must follow

Nobody: it only adds.
