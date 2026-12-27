# Contract vnext

Frozen by the merge queue from v273 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `SelfView` (a blueprint's `access.self_update`) gets `until`, default none: an `UntilDecl { set, fields, open }`
  (k-onboarding-own-answers). `fields`, some of the self-update fields, are the record's own person's only while the
  field `set` holds no value, and only those the agency lists under the `text_list` key `open` (every one without
  it); then they need `edit`. Checked at load: `set` a field outside the grant, `fields` some of its fields, `open` a
  `text_list` key whose `allowed` are among them; a `self_view` or `guardian_view` refuses `until`.
- Record lists add the row flag `_can.self_answers` on an entity whose `self_update` has `until`: whether the caller
  may set the open `until` fields on that row now. `_can.self_update` keeps the fields outside `until`.
- Tutoring `individual`: `self_update` adds the person's answers (situation, sector, employer, establishment,
  curriculum, department, address, postal code, city, birth date) under `until: { set: record_validated_on, open:
  person.own_answers }`; new tenant key `person.own_answers` (text_list, every answer by default).

## Who must follow

- Packs: none (the field is optional). A pack that wants a person's answers to close at a step adds `until`.
- The apps: a person's form offers the `until` fields where `_can.self_answers` is true, the other self fields where
  `_can.self_update` is.
