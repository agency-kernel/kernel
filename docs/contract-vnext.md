# Contract vnext

Frozen by the merge queue from v189 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A guardian writes their child's `guardian_view` fields (f-guardian-child): a write of those internal fields by a
  caller who reads them on that row as a guardian of its person (`view_guardian`) is no longer refused
  `field.hidden`. Every other internal field still is. In the tutoring pack, a parent may create the record of a
  learner already listed as their child at a site where they are a parent, with its birth date, address and contacts,
  never suspended or archived.
- A create that gives a person another record of a kind they already hold (`access.person_status`) is refused 409
  `identity.kind_held` (new reason) unless the caller may `edit` each of their records of that kind.

## Who must follow

Nobody has to. A parent's form for their child's record may offer the `guardian_view` fields.
