# Findings: feat/manager-sessions

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Demo lane A1, U4. Test in `crates/server/tests/planning_server.rs`; mutations in
`tests/mutations.d/planning-server.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| a1-1 | Network managers saw no session at all: the occurrence, series, participation and period policies named coordinators, providers and families, never managers | Managers see every session of their agency with its series, participants and period, at every site, read-only: view only, in one delimited block at the end of `policies.cedar`; planning and every change stay with coordinators and providers | `a_network_manager_sees_every_session_and_changes_none` (both sites seen; no edit, cancel or create; another agency's manager sees nothing); mutations `manager-sees-sessions`, `manager-sees-participations`, `manager-sessions-read-only`; the role-scope test `memberships_give_each_role_its_own_scope` now expects every session for the manager role (its own permit, not a lent scope; the five other roles still check scope lending) | 004 | enforced (tier 1) |
