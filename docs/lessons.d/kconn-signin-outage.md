| ID | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| conn-62 | No test held what a person is told when the database fails the lookup of their sign-in; a 401 there signs out everybody who is signed in, at the worst moment | A fault while a person is looked up is a server error that names nothing of the database, never "not signed in" | `a_lookup_the_database_fails_is_a_server_error_and_no_sign_out`; mutation `signin-outage-no-sign-out` | 006 | enforced |
