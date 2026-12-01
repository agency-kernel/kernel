# Contract vnext

- **Status:** written by `tools/contract/bump.py` from contract v36, on branch `kd4/bulk-create` (D18 bulk create,
  lane KD4b). The merge queue numbers it (main's newest + 1) when the branch lands.
- **Files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are v36's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: two refusal reasons; nothing removed or narrowed on the wire. Behaviour tightens on delegations and
acting for someone (review of the bulk create, decided).

- `delegation.admin_subject` (403): a delegation whose subject is a tenant-wide admin (an admin role over a scope that
  manages every unit). Nobody writes one, an admin neither. It is answered only after the reach check: a writer who
  does not reach the subject gets `membership.beyond_reach`, the answer an unknown id gets.
- `delegation.same_person` (422): a delegation whose actor and subject are the same person.
- A delegation a user writes (create, update, command) is held to the writer's reach: the subject, and the actor
  unless it is the writer, must be people one membership of the writer wholly reaches (`membership.beyond_reach`
  otherwise, a person with no membership too). `delegation.yaml` closes its lists: create takes `actor_id`,
  `subject_id`, `org_unit_id`, `until`; update takes `until` only.
- `X-Acting-For` a tenant-wide admin is `auth.acting_for_not_allowed`, whatever delegation or guardianship exists,
  including a delegation written before the subject became an admin. Bulk jobs sent acting for someone are judged
  again when they run: a delegation that ended meanwhile makes the job write nothing.
- `POST /v1/bulk/{entity}/create` (bulk create, CSV import): `generic_api` entities only (`entity.unknown`
  otherwise, for bulk commands too); a module's create is `record.module_only` (refused by the kernel, whoever
  calls); at most `bulk.create_max_items` rows (declared ceiling, default 50). A replay key is per sender and per
  subject.

## Who must follow

- Back office (delegations screen): show `delegation.admin_subject` and `delegation.same_person` from their reason
  texts (English given in `packs/core/i18n/en.yaml`); offer only reachable people as actor and subject.
- Import screen: send rows as `{ "items": [ { "fields": {...} } ] }`, at most 50, and read each row's outcome.
- Translations: `reason.delegation.admin_subject`, `reason.delegation.same_person`,
  `config.bulk.create_max_items`.
