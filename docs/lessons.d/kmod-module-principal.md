# Findings: kmod/module-principal (a module acts as a declared principal)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-module-principal-1 | The matching rules must read internal person fields (gender) for a caller who may not see them, and a module had no context of its own: only the caller's or a cause's (`system_flow` reads no person). Widening the flow principal would widen every flow | A module that must read as itself acts as a principal declared in `automations.yaml` (role `system_<id>`, its own policy file), built by `Manifest::principal_ctx`, which returns none for an undeclared id; never as a cause | `server/tests/matching.rs` `a_module_acts_only_as_a_declared_principal`; mutation `module-principal-declared-only` | 008 | done |
| kmod-module-principal-2 | The first run of this branch's mutation "survived": its `run` lacked `--all-features`, so the server test binary (`#![cfg(feature = "testkit")]`) held 0 tests and passed with the protection removed. `scripts/mutate.sh` does not refuse a run that executes no test. The same happened on the next branch for an entry without `needs: [db]`: the server test found no database, returned early and passed | A mutation's `run` for a server test carries `--all-features`, and a mutation run that executes 0 tests should count as a failure of the check, not a survival (gap for the mutation tooling) | `tests/mutations.d/kmod-principal.yaml` (fixed); the tooling refusal is not built | - | open |
