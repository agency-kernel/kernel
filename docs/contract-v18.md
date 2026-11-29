# Contract v18

- **Status:** frozen by `tools/contract/bump.py` from [contract v17](contract-v17.md) (main's newest), on branch
  `feat/field-masks-2`. Numbers follow landing order; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v18/surface.txt`; `http.json` and `http-modules.json` are v17's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one blueprint key and one reason code; no route, envelope or type removed or narrowed.

- `access.internal` (blueprint, `AccessDecl::internal`, default empty): fields a reader sees only where Cedar permits
  the fourth kernel action, `view_internal`, on the record (ADR 004 amendment, field masks). Elsewhere they read as
  null in every read path, and filters, searches, sorts and counts on them find nothing hidden. A record's history
  shows such a reader no command inputs, no entry of a write that may set an internal field and no entry of the
  same transaction. At load, an internal field may not be read by an overlap rule (`conflicts`), carried in a
  message payload (`notify`), be a reference label's `of`, another entity's count `by` or a relation's `to`, nor
  be followed by an automation (its trigger, condition or fan-out filter) or a cascade, nor be written by a
  cascade from another blueprint, nor be read by a derived state, an instant, a timer, a participation or a `set`
  of a visible field. A policy reading an internal attribute must grant `view_internal` under the same condition
  (a tenant's set that does not is refused `access.policy_invalid`). A page's `can.create` is false where
  every create would be refused `field.hidden`.
- `field.hidden` (403, `field`): a write by a caller who may not see a record's internal fields that sets one of them,
  or whose checks (a guard, a lock, a record rule, a dependent's rule, a command's subject or `set`) read one, on the
  record or on a related record the caller may see (`field` is then `<relation>.<field>`); and a write of a column
  of a unique index naming an internal field, duplicate or not, for a caller whose `view_internal` does not cover
  every row. The same answer whatever the field holds, and
  the row's action flag is off where the write would answer it.
- The generated Cedar schema names `view_internal` among the actions (`packs/tutoring/access/schema.cedarschema`).

## Who must follow

- Pack authors: declare `access.internal` where a record a wider audience may read holds staff-only fields, and grant
  `view_internal` to every role and module principal that must read, write or check them, here or through a
  relation. A new role sees no internal field until a policy grants it.
- HTTP clients: an internal field may come back null on any read, a write's answer and a preview; a history may hold
  fewer entries for one reader than for another; show `field.hidden` with its label like other 403s.
- Modules: reads as their principal are masked like anyone's; a module that reads an internal field needs
  `view_internal` for its principal.
