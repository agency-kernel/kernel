# Contract vnext

Numbered by the merge queue when the branch lands. Changed: `surface.txt`.

## What changed

- `site_profile` counts, to read, sort and export, under the reader's own view: `learners_active`, `tutors_active`,
  `service_volunteers_active` and `meeting_count`. They count records: a person with two active records at a site counts
  twice, as in the people list. An archived meeting is no longer counted.
- A count's `where` takes a field that holds several declared values: the rows that hold one of the listed ones (no `null`).
- `ref_item.area` (optional): where an item is, written exactly as the department on people's records is.
  `individual.establishment_id` is one of `establishment_department` when that is given, or one without an area (404
  `field.ref_not_found`; 422 `field.choice_outdated` when the department changes alone).
- `site_profile.managed_by` (an active staff `individual`, 422 `site_profile.manager_not_staff`) with `managed_by_label`: who
  follows the site, to read, filter, sort and export. It opens nothing to them. A reader who may not see that person gets
  the id with a null label, and no row when they filter by it.
- Setting `site.near_roles` (a list of roles, empty by default): such a role is given at a site, by its seat or its scope,
  only to someone whose active staff record says the site's department and is linked and visible to the giver (409
  `site_profile.other_department`, the same for a hidden record and for none). An invitation gives its role before it
  links the record, so a new person is invited with another role first. Units below a site are not asked.

## Who must follow

A screen that gives a role shows the new refusal. The rest is optional. The site counts, a count's `where` on a list and
`ref_item.area` came with parts 4 and 5 of the same row, which changed no contract file.
