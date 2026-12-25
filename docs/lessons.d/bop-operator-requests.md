# Lessons from bo-operator-requests (ADR 029)

| Rule | Check | Status |
|---|---|---|
| A rule that needs two people keeps at least two of them: the removal that would leave one is refused, also when two removals run at once. | `two_removals_at_once_leave_two_admins` | test |
| A table that says who holds power is written by the app role only through a trigger that asks for the confirmed request. | `the_database_adds_and_removes_no_operator_without_a_confirmed_request` | test |
| Migrations named `NEXT_` run by name: one that alters a table sorts after the one that makes it. | every test database | test |
