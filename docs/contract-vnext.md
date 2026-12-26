# Contract vnext

Frozen by the merge queue from v227 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `POST /v1/records/individual` by a tutor, once the agency lists tutors in `people.create_pupil_roles` (off at first):
  a learner without an account, at a site where they tutor. A department, a programme or a follower
  (`managed_by`) is refused: the site's staff set them.
- Manifest: `Field.ref_member` (optional): a create may point this reference to an org unit at a unit where the writer
  holds a membership, though they do not see its record; the policies still decide the create.
- A create by who may not read a record's hidden fields is refused `field.hidden` when it sets one, or when a rule reads
  one the new record gets a value for; no longer for a rule that reads one the record leaves empty.
- A pair's `provider_phone` and `provider_email` (`shared_by` with `where`, contract v206) also count the record of a
  tutor whose kind is staff; still not one they have as a guardian.

## Who must follow

Nobody has to.
