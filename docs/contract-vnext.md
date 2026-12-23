# Contract vnext

Frozen by the merge queue from v111 or later (it numbers it when the branch lands). Changed: `surface.txt`,
`http.json`.

## What changed

- A new record, `legacy_ref` (`/v1/records/legacy_ref`, managers only): the id a person, pair, school or session had in
  the agency's previous software. People, pairs, units and sessions gain a read-only `legacy_id`, null for any other
  reader. One more refusal code, 422: `legacy_ref.record_of_kind`; one more config key: `legacy.source_name`.
- A blueprint's `create` may declare `from_settings`: fields the kernel fills with the tenant's value of a text setting.

## Who must follow

Nobody for the old ids: `legacy_id` is a new, optional answer, null until an agency keeps some.
