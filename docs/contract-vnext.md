# Contract vnext

Frozen by the merge queue from v72 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `UpdateDecl.as_caller` (G35), create only: uuid fields of the blueprint that hold the caller. The kernel fills
  one the create leaves out with the caller's user id and refuses any other value with 403 (as a create the access
  rules refuse), before any read or write, so a unique index on the field only ever answers for the caller's own
  row. The field must be in `create.fields` and never in `update.fields`. On a table without a scope attribute, a
  person attribute that is such a field is left out of the reach check (`reach::records_inside`): it names only the
  member's own row. Additive: a blueprint without it loads and behaves as before.

## Who must follow

- Packs: nothing to change. A blueprint with a per-member record (settings, preferences) declares
  `create: { as_caller: [actor_id] }` instead of relying on a Cedar condition alone, which leaves a 409 duplicate
  answer for another member's existing row.
- Clients: none; a create may now leave the member field out.
