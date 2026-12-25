# Contract vnext

Frozen by the merge queue from v174 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: people book their own meeting (scheduling module), for themselves or for the child they act for
  (`X-Acting-For`): `GET /v1/bookings/open` (`items`: the slot, `places_left`, `booked`; never who else is booked),
  `POST /v1/bookings/{id}` and `POST /v1/bookings/{id}/cancel`; a slot not offered to them is 404. New reasons
  `booking.*` (409), new keys `booking.types`, `booking.audience_roles`, `booking.single_types`, `booking.default_places`
  and `booking.slots_max`.
- Tutoring pack: a participation gains `booked_by` and `given_back` (whoever staff took off a meeting is not
  offered it again). New declared principal `booking`.

## Who must follow

Nobody: two new fields, three new routes and new keys. Requests work as before.
