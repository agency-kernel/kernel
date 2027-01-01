# Lessons of boui/admin-manager

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-68 | The owner moved the tutoring pack's admin role from the coordinator to the manager (30 Dec). About 300 kernel and server tests seated their admin as a network coordinator, and that one person also wrote records a manager may only read (a manager views sessions, a coordinator plans them): seating the admin as a plain manager broke as many tests as it fixed. | A test's admin is seated with `testkit::bootstrap_admin`, one person holding the pack's admin role and the coordinator's record rights; a test about what a coordinator may do seats a coordinator alone and says so. | `tests::settings::a_coordinator_is_no_admin_a_manager_is` (kernel) and the mutation `boui-admin-roles-manager`: put `admin.roles` back to the coordinator and the test fails. | 004 (amendment 30 Dec) | open |
