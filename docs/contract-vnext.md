# Contract vnext

Frozen by the merge queue from v262 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Filters an agency may add

- `GET /v1/filter-catalogue/{entity}` (new): every filter an agency may add to a list, for the settings' editors
  (`docs/filters.md`). Blueprint: `access.sensitive`, fields an agency may not choose unless the pack filters by them.
- Follows: nobody; a pack may name its sensitive fields.
