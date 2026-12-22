# Lessons from bok-roles-access (roles and access, read only)

| Rule | Check | Status |
|---|---|---|
| To describe what a role may do, probe the live engine with stand-in ids for the caller, scope, units, children and pairs, and name them back; an empty scope reads every scoped rule as "never", and a second parser of the policy text would drift from what `residual` enforces (forbids, the tenant check). | `crates/server/tests/settings_access.rs` (forbid as exception, a tenant's own set) and mutations `access-explain-*` | test |
| Taking a residual's condition tree apart belongs in `crates/kernel/src/access/` (C125): a feature module gets structured clauses from there, never `Cond` itself. | fitness `one_renderer` | fitness |
| A read-only route that also validates its query refuses access first: run the kernel's access decision before a 422 on a missing parameter, or the probe of a reader without access sees the 422. | `crates/server/tests/settings.rs` kernel route probes | test |
