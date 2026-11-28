# Findings: fix/client-id-every-create (client-chosen ids on generic creates)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| fix-client-id-every-create-1 | The generic create took a client's `id` on an entity with no `create.fields` list (`cohort`): the id is unique per tenant, so a coordinator got 409 `record.duplicate` for a hidden cohort's id and 201 for a fresh one, an existence oracle (GA17). Entities with a create list refused it only because `id` was not on their list | A client never chooses a record's id, on any entity, written or previewed: the edge's create goes through `Kernel::client_create`, which refuses `id` (`field.not_creatable`, 422) before any read, the same answer for a hidden, a fresh or a create-listed id. Module code still names ids through the port (`Records::create`, `Write::Create`) | `records.rs` `a_client_chosen_id_is_refused_on_every_create` (hidden id, fresh id, create-listed entity, each written and previewed; nothing stored under the id); mutations `client-id-refused-every-create`, `client-id-edge-wired` | 024 | enforced |
