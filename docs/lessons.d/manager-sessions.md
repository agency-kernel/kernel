# Findings: feat/manager-sessions

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Demo lane A1, U4. Test in `crates/server/tests/planning_server.rs`; mutations in
`tests/mutations.d/planning-server.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| a1-1 | Network managers saw no session at all: the occurrence, series and participation policies named coordinators, providers and families, never managers | Managers see every non-archived session of their agency (`hide-archived` still applies) with its series and participants, at every site, read-only: view only, in one delimited block at the end of `policies.cedar` (periods every member already sees, `members-see-periods`, so no permit of their own); planning and every change stay with coordinators and providers | `a_network_manager_sees_every_session_and_changes_none` (both sites seen; edit, cancel, create and a series change each refused 403 `access.forbidden`; the generic row's flags `edit`, `cancel`, `move` all off, GA5; another agency's manager sees nothing, which pins RLS and the tenant predicate, not the Cedar tenant clause the RLS already covers); the role-scope test `memberships_give_each_role_its_own_scope` expects every session for the manager role (its own permit, not a lent scope) and checks that user still cannot change site B's session; mutations `manager-sees-sessions`, `manager-sees-participations`, `manager-sessions-read-only`, `manager-creates-no-session`, `manager-edits-no-series` | 004 | enforced (tier 1) |
