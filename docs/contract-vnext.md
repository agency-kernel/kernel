# Contract vnext

Frozen by the merge queue from v66 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `ListDecl.audience` and `AudienceDecl` (G108): a blueprint's list may declare an audience, `roles` (a filterable
  multi-select) and `mode` (a filterable single choice), at least one. `?audience=me` lists only the rows whose
  roles are empty or hold one of the roles the reader holds in this session (declared options only), and with
  `audience_mode`, whose mode is empty or that mode, inside the reader's view and with their other filters.
  Additive: a list without an audience behaves as before.
- New reason `list.no_audience` (422, `entity`): `?audience=me` on a list that declares no audience.

## Who must follow

- Packs: nothing to change. A list of items meant for some roles or modes (tutorial videos) declares
  `list.audience`.
- Clients: `?audience=me` may answer `list.no_audience`; show its message.
