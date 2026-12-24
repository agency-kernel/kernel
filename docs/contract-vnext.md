# Contract vnext

Frozen by the merge queue from v120 or later (it numbers it when the branch lands). Changed: `surface.txt`, `http.json`.

## What changed

- School years. A cascade may `create` one related record for each span of a setting when its record is created
  (`CreateEach`). A new key type `span_set` holds yearly spans (`name`, `starts`, `ends` as `MM-DD`, both included). A
  blueprint's `access.set_by` names, for a field, the setting whose roles may set it: 403 `field.role_only` (`field`).
- Periods: `school_year_id` (a term's year), created with the year; a `code` is unique per agency (409
  `record.duplicate`); `period.year_of_term` (422) refuses a school year on anything but a term, and
  `period.year_of_unit` (422) one of another org unit; an id that is no school year is `field.ref_not_found` (404);
  archiving a year archives its terms; `target` is set by the roles of `period.target_roles`.

## Who must follow

A pack that declares none of these keys loads and answers as before.
Clients that let a coordinator edit a period's target: the server now refuses it (managers only in the tutoring pack).
