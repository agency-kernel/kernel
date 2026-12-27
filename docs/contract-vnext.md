# Contract vnext

Frozen by the merge queue from v255 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `Blueprint.coded` (`CodedDecl`, `CodeTable`): a text field read from another by a table of first digits, which a tenant's
  setting picks. A write that sends another code is refused with the declared 422 reason.
- `site_profile.department`, read from the postal code: a field to create, change, filter and sort by. Its reason is
  `site_profile.department_mismatch` (`field`, `expected`).
- The setting `site.department_table` (`none` or `fr_departments`; `none` unless a pack says otherwise, `fr_departments` in the
  tutoring pack), for platform, pack and tenant.

## Who must follow

Nobody: the new parts are optional. A form that shows the department reads it back after a save, since the postal code
decides it. A stored site without a department gets it the next time its postal code or country is sent, even unchanged.
