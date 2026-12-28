# Contract vnext

Frozen by the merge queue from v324 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: a meeting and a series of them take `target_situation_ids` (on create; on an edit of one session): only people in
  one of those situations, by their live record of the role that books (a guardian's own, also when they act for their
  child), are offered it or book it; whoever has a place keeps it, and so does their family. The situation is the one the
  person declared until their file is validated. `booking.slots_max` cuts the list of slots only.
  `GET /v1/bookings/{id}` answers one slot. `GET /v1/bookings/{id}/invited` (staff) answers `items`, the user ids of the
  people it is meant for who have no place, and `more`. New keys `booking.targets` (pack) and `booking.invited_max`.

## Who must follow

Nobody: new fields, routes and keys; a blueprint that declares none of the new keys loads and checks as before.
