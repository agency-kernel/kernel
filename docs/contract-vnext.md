# Contract vnext

Frozen by the merge queue from v187 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: `POST /v1/bookings/{id}/attendance` (`party_id`, `attended`): staff confirm who came to a meeting that was booked,
  which dates the booker's onboarding step (`done_on`).
- Tutoring pack: a confirmed attendance at a welcome meeting is fixed (`field.locked`).

## Who must follow

Nobody: new fields, routes and keys; a blueprint that declares none of the new keys loads and checks as before.
