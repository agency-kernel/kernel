# Contract vnext

Frozen by the merge queue from v172 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Row k-call-rating: new route `POST /v1/occurrences/{id}/rating` with `stars` (1 to 5, or left out or null for "not
now"). It answers 201 with `stars` to a person in the session's call (the join rules) whom `video.rating.ways` names by
the way they joined, while the session is live, from the window's opening until `video.rating.hours` after it closes;
anyone else, or at any other time: not found. Once per person per session: a second answer is refused with the new
reason `call.already_rated` (409). The join answer's `room` gains `rating` (bool): whether this person is to be asked
after hanging up.

## Who must follow

A call page may ask, after hanging up, a person whose join answer had `rating: true`; one that never asks still works.
No existing route or answer changes, beyond the added field.
