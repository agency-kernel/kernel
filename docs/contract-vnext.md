# Contract vnext: the classes of a school, and specialties by level and by school (k-school-classes)

Frozen by the merge queue from v300 or later (it numbers it when the branch lands). Changed: `surface.txt`, `http.json`.

## Classes

- New entity `school_class` (module `scheduling`): `site_id`, `school_year_id` (a school year), `name`, `level_id` (a
  level of the agency's list), `status` (`active`, `archived`), with the labels of the three. Filters by site, year,
  level, name and status. Commands `archive` and `reactivate`. The school and the year are fixed at creation.
- One class per school, year and name, whatever its case: a second is refused, 409 `record.duplicate`, an archived one
  included. The spaces around a name are not kept. `name_key` is what names are compared by.
- Read by managers, remote coordinators and the coordinators of the school; kept by managers and those coordinators.
- A field's `rules` may say `trim: true`: the spaces around a text sent are not kept.

## Specialties

- `ref_item.level_ids` (and `level_labels`): the levels a specialty is taught at, none for any, in the order sent;
  `contains_any` filters by it. Only active levels whose `cycle` is `high`, and only on a specialty: 404
  `field.ref_not_found` otherwise.
- `site_profile.specialty_ids` (and `specialty_labels`): the specialties a school teaches; `contains_any` filters by it.
  Only where `school_type` is `upper_secondary`: a school of another type stores none (a
  form rule: sent, they are emptied), and a change to another type clears them.
- Follows: the console's lists of levels and specialties, a school's page. Nothing existing changes.
