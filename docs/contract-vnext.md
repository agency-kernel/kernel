# Contract vnext

Frozen by the merge queue from v93 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Roles and access, read only (bo-roles-access): `kernel::access_explain` (`AccessQuery`, `AccessDoc`,
  `AccessItem`, `Clause`) and `Kernel::access_explain`. Routes, same access as `GET /v1/settings` (Cedar `view` on
  the tenant's settings):
  - `GET /v1/settings/access[?role=&entity=&action=&locale=]`: `{ "roles": [...], "entities": [...], "actions":
    [...], "items": [{ "role", "entity", "action", "decision": "always" | "never" | "when", "when": [[clause]],
    "unless": [[clause]], "sentence" }] }`, from the tenant's live policy set (its published one, else the pack's).
    A clause is `{ "kind": "in_scope" | "in_units" | "children" | "paired" | "is_self" | "not_self" | "compare" |
    "compare_now" | "is_set" | "is_unset" | "other", "field"?, "op"?, "value"?, "text"? }`; `sentence` is worded
    in the caller's locale from `packs/core/i18n/access.<lang>.yaml`.
  - `GET /v1/settings/access/check?role=&entity=&action=[&locale=]`: the one item; a missing name is 422
    `field.missing`.
  - An unknown role, entity or action is 422 `access.unknown_name` (`what`, `name`), never answered `never`.
- New reason code `access.unknown_name` (422).

## Who must follow

Nobody: new routes and a new code only. A member's or one record's check comes in a later version.
