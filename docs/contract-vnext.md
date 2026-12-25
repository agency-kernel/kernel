# Contract vnext

Frozen by the merge queue from v185 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A tutor's `pupils_wanted` (1 to 100) and `programme_ids`, the programmes they offer to teach in, with their
  `programme_labels` on list rows; on another kind of person they are refused, 422 `individual.offer_of_tutor_only`.
- A person's email address or phone number held by someone else the caller sees is refused, 409
  `individual.contact_taken` with `field`; the tenant's setting `person.unique_contacts` names the unique ones (both at
  first). A guardian and their children share. Held by someone the caller does not see, it is saved with the answer a
  free one gets. Contacts already stored twice stay until they are changed.
  Taking a person's record from the account it names (`actor_id`), or giving it to another, asks for all its contacts
  again.
- A blueprint may declare `unique_contacts: { fields, setting, shared_by, refused }`.
- `POST /v1/bulk/{entity}/{command}?dry_run=true` previews: the same job, every item tried and undone, its results what a
  real run would answer. The job carries `preview`; a previewed create's results name no record (`id` null). Items of
  one run (`bulk.chunk_items`) see each other, those of two runs do not. Any other query parameter is now refused, 422
  `field.unknown`.
- A bulk create takes up to 500 rows (50 before); `bulk.create_max_items` goes up to 5000, and a tenant only lowers it.
  A platform that raises it raises `edge.body_max_bytes` (1 MiB at first) with it.
- `/v1/meta/{entity}` gains `import`, null or `{ columns, duplicates, max_rows }`: what the agency set for a file.
- A person imported twice is refused, 409 `individual.import_duplicate`: equal, without case, in every field of the
  tenant's setting `person.import_duplicates` (last name, first name and birth date at first) to an earlier row that
  passed, named by `like_item` (its index), or to a person the importer sees. A row leaving one of them empty is not
  compared. `person.import_columns` names a file's columns; empty, the page's own.
- A blueprint may declare `import: { columns, duplicates, refused }`.
- A person's `share_phone` and `share_email` (false at first): whether the families of their active pairs read their
  phone number and email address. Only the person changes them, on their own record; anyone else is refused, 403
  `field.own_person_only` with `field`. A create does not take them.
- A pair gains, on list rows and its detail, `referent_label`, `provider_phone` and `provider_email`. The last two read
  only for the pupil and their guardians, while the pair is active and the provider shares that contact; null otherwise,
  staff included (they read it on the person's record).
- A blueprint's `access` may declare `own_only`, and a lookup `shared_by` with `states`.

## Who must follow

Nobody.
## Who must follow
For special needs, a client that wrote or filtered `profile_flags` by `special_needs` gets 422, and uses the new record.

An app that shows a family how to reach its tutor reads the two new columns of the pair, and offers the tutor the two
choices on their own profile.

A client that imports people may be told `individual.import_duplicate` for a row it could import before; an agency that
wants none empties the setting.
