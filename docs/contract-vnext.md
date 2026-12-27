# Contract vnext

Frozen by the merge queue from v265 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## A list searches a looked-up name

- Blueprint: `list.search` may name a text lookup of `read_model.lookups`. `?q=` then finds a record by the name this
  reader sees on it, and `contains` is taken on that lookup (`docs/filters.md`). Nothing else changes for a list that
  names none.
- Tutoring: `GET /v1/records/membership` takes `?q=`, over `person_label`.
- UI schema: `nav.search.sources` takes up to six (was four).
- Follows: nobody; a page may add the search to its members list.
