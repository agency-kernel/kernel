# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Sync to an outside CRM (ADR 041, c-crm-sync part a):
  - `PATCH /v1/settings` takes an optional `confirmed`: `{ "<key>": ["<value>"] }`. A key declared `confirm: true`
    takes no new value without it: `settings.confirm_needed` (422, `key`, `values`). Drafts, publish and restore never
    confirm, so they get the same refusal. `GET /v1/settings/explain` gives `confirm` per key,
    and `pairs`: each value is `option=name`, not an option alone.
  - `kernel-api` gains the module `crm`: `CrmPerson` and the port `Crm` (`put`, `remove`). Not a module capability.
  - `manifest` gains `Manifest::crm` (`crm.yaml`: `CrmPeople`, `CrmField`) and `KeyDecl::confirm`,
    `KeyDecl::pack_choices`, `KeyDecl::pairs`.
  - Part 2: `Crm::plan` and `CrmPlan`; `manifest` gains `CrmLeft`; `kernel::crm::CrmSync` runs in the worker. Config keys
    `crm.people`, `crm.sync_at`, `crm.remove_when_off`. Kernel tables `crm_people` and `crm_runs`.
  - New config keys `crm.sync`, `crm.fields`, `crm.sensitive_fields`, `crm.names`, `crm.simulator_key`, and the
    provider `crm-simulator`. New refusal codes `crm.not_connected`, `crm.switched_off`, `crm.nothing_chosen`,
    `crm.same_name`, `crm.refused` (409) and `crm.unavailable` (503).

## Who must follow

The console asks for the confirmation of a key with `confirm: true` and sends the names under `confirmed`; until then
it shows the refusal, which names them.
