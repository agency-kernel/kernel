# Contract vnext

Frozen by the merge queue from v101 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: a `rederive` cascade gains `on_set` (derive again when one of these fields changes). Derived rules read
  `attendance` on `participations` where the pack holds the field and hides it from no reader.
- Tutoring pack: an in-person tutorial or meeting is settled by its recorded attendance, and again when that changes
  after the end; a field event is done by the clock.

## Who must follow

Nobody. A blueprint that declares none of the new keys loads and runs as before, and no route changes shape. A client
that treats a settled session as final reads it again after its attendance changes.
