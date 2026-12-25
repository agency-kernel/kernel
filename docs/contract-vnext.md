# Contract vnext

Frozen by the merge queue from v169 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint's `create` may declare `by_role: { field, roles: { <option>: <key> } }`: for each option of a required
  closed list, the `text_list` setting naming the roles that create such a record. The access policies stay the
  ceiling, and a listed role creates only where that role itself reaches. A change of the field is held to it too.
  A tenant's own published policy that lets another role create such a record also needs that role listed.
- People use it. Four config keys, managers only until an agency says otherwise: `people.create_teaching_roles`,
  `people.create_pupil_roles`, `people.create_family_roles`, `people.create_staff_roles`.
- `GET /v1/settings/access` and its `check` count the lists in: a role listed for no kind answers `never` for a create,
  one listed for some gets a clause naming each kind.
- The list answer of such an entity gains `creates`: `{ kind: [...] }`, the kinds the caller creates. `can.create` is
  true when there is at least one.

## Who must follow

Nobody at first: managers create people as before. A coordinator who changed a person's `kind` now gets 403 until the
agency lists their role for the new kind. A client that hides its create button reads `creates` to hide it per kind.
