# Contract vnext

- **Status:** written by `tools/contract/bump.py` from contract v37, on branch `kd4/role-labels` (G106, lane KD4b).
  The merge queue numbers it (main's newest + 1) when the branch lands.
- **Files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are v37's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one blueprint field rule; nothing removed or narrowed.

- `rules.value_labels` (`FieldRules`): known values of an open text field, each with a label
  `option.<entity>.<field>.<value>`. Unlike `options` it is not a closed list: no database check and no write refusal.
  `GET /v1/meta/{entity}` serves the values as the field's `options` (value and label), with `rules.value_labels` set
  and `rules.options` absent; CSV export writes their labels. Refused at load beside `options`, on a non-text field, or
  for a value listed twice.
- `membership.role` declares value labels for the roles of `access.role_order` (learner, parent, tutor, referent,
  remote_coordinator, coordinator, manager), in English and French.

## Who must follow

- Admin pages listing memberships: show the role's name from meta (`fields[role].options[].label`); a role with no
  label (a test-only or system role) shows its code.
- A client that read `options` as "the only allowed values": check `rules.options`; with `rules.value_labels`, other
  values are allowed.
- Translations: `option.membership.role.*` (English and French given).
