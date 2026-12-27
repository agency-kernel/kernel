# Contract vnext

Frozen by the merge queue from v275 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `AccessDecl` gains `person_rights` (`BTreeMap<String, PersonRight>`, default empty): a right staff give one person
  on their own record (k-tutor-creates-pupil). Each key is a `bool` field of the blueprint; `kinds` are kinds of its
  `person_status` whose records give it, `roles` the roles of those kinds that carry it. A caller holds it in those
  roles while a record of theirs of those kinds, with no closed status, sets the field; policies read
  `Role::"<role>".rights.contains("<field>")`. The load refuses a field that is not a bool, one in `self_update`, a
  kind that is not a `person_status` kind, a role that kind does not carry, and an empty list.
- A new reason `field.own_right` (403, params `field`): a write that leaves a right on, on a record whose person is
  the caller, and changes the right, the person or the kind, whatever the caller may edit.

## Who must follow

- Packs: nothing, unless they declare `person_rights`. A blueprint without it loads as before.
- Tenant policies: the `Role` entity gains a `rights` set attribute. Policies that never read it are unchanged.
- Clients: show `field.own_right` like other field refusals. The tutoring pack's `individual.adds_pupils` is a new
  field; a tutor listed in `people.create_pupil_roles` now also needs it set on their tutor record to add a pupil.
