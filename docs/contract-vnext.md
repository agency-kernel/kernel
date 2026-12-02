# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `kd6/self-profile-2` (back office lane KD6: G6 self edit,
  G86 "my profile", D49), on kernel main 90e6ea3; the merge queue numbers it at landing (main's newest + 1).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are v37's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: a blueprint declaration, a kernel action, a list and read argument and one reason code; nothing removed or
narrowed for existing callers.

- `access.self_update { by, fields }` (manifest `AccessDecl::self_update`, type `SelfView`): the fields the record's
  own person may change themself. An update that sets only those fields runs where the caller may `edit` the row, or
  may `self_update` it and is the person `by` names, acting as themself (no `X-Acting-For`); an update that sets any
  other field needs `edit` (a visible record answers 403 `access.forbidden` or `field.hidden`, as before), and a record
  outside the caller's view is 404 as an unknown id. Load checks: `by` is a `User` attribute; at least one field; each
  one a plain update sets, never an access attribute's field, internal only if `self_view` shows it to the same person.
- Kernel action `self_update` (sixth; Cedar schemas declare it on their `appliesTo` action list). The tutoring pack
  grants it in its self-edit policies only, under the self profile's own conditions (the role that goes with the
  kind, held at the site exactly, not archived or suspended).
- Tutoring `individual`: `self_update { by: actor, fields: [first_name, last_name, phone] }` (D49).
- A write's answer shows the `self_view` fields to the row's own person, as a read does (it masked them before).
- `self=true` on `GET /v1/records/{entity}` (and `/count`, `/export.csv`) and on `GET /v1/records/{entity}/{id}`: only
  the rows whose person attribute (`self_view`'s or `self_update`'s `by`) is the caller, inside their view; another
  person's id reads 404 as an unknown id. Only `true` or `false` (`field.wrong_type` otherwise); an entity without a
  person attribute answers 422 `list.no_self` (new reason, params `entity`).
- List rows of an entity with `self_update` carry `_can.self_update`: the caller may set those fields on that row now.

## Who must follow

- The UI: "my profile" reads `GET /v1/records/individual?self=true` (the caller's own entry, staff included) and
  offers the self-edit form (first name, last name, phone) where `_can.self_update` is true; it sends only those
  fields. Never send `X-Acting-For` for a self edit.
- Other packs: a person edits their own record only where their policy set grants `self_update` and the blueprint
  declares `access.self_update`; Cedar schemas list `self_update` among their actions.
- Translations: `reason.list.no_self` (English given).
