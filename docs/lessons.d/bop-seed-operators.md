# Lessons from bo-seed-operators (ADR 029)

| Rule | Check | Status |
|---|---|---|
| A test sign-in keeps the walls of the real one: dev operator tokens have an issuer of their own, as operators have an audience of their own, so neither kind opens the other's routes, and there is no operator door unless a server asks for it | `each_seeded_operator_signs_in_as_their_role_and_only_to_the_platform`, `without_being_asked_for_there_is_no_operator_door`; mutations `bop-dev-operator-token-opens-no-tenant`, `bop-dev-member-token-opens-no-platform`, `bop-dev-operator-door-is-asked-for` | test |
