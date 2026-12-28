# Contract vnext

Frozen by the merge queue from v265 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/history/{entity}/{id}`: each entry has `changes`, a list of `{ field, from, to }`: the old and the new value of
  the fields that change moved, as the record serves them (a reference as its id, null for none). It is always there, and
  empty for a reader who may not read the values, for a creation and for changes made before this version.
- Setting `people.history_roles`: the roles that read the values on a person, each on the people it reaches itself
  (coordinators and managers by default). A role without `view_internal` on the person (referents, remote coordinators) may
  be added, and reads the steps of the sign-up only: an update stays hidden from it whole, as before.
- A surname the agency stores short, the account behind the person, notes, files and the agency's own fields leave no value.
- Manifest: a blueprint may declare `history: { fields, roles_key }`. The tutoring pack does on `individual`.

## Who must follow

- A screen that shows a person's history may show `changes`; ids are to be named through their own lookups.
- Whoever erases a person empties `trail.changes` with the typed text of the trail.
