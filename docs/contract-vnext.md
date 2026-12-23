# Contract vnext

Frozen by the merge queue from v111 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Row k-video-join-who: who else may join a record's video call. `VideoDecl` gains `guardians` (participant roles
whose holders' guardians may join, under their own name) and `staff` (a new `StaffJoin`: `field`, `values`, `roles`:
holders of those roles join, on records whose text field holds one of those options, when they see the record under
their own view). Both default to nobody (`[]`, absent), so a blueprint without them keeps its meaning. The join route's
answer gains a body with only `opens_at` before the window, for a person who may join (anyone else: not found, as
before); module route envelopes are unchanged.

## Who must follow

Pack authors who want guardians or staff in their calls declare them under `video` (the tutoring pack does:
`guardians: [beneficiary]`, staff on meetings). A client of the join route treats an answer without `room` or
`join_url` as not yet open (`opens_at`); the spike's call page already shows nothing to join for it.
