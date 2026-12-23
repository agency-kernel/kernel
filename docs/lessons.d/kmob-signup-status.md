# Findings: lane K-MOB, kmob/signup-status

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmob-11 | kmob/signup-status (k-signup-screen part B): a person signed in at the provider who is not a member could file a sign-up request but read nothing before or after. The form had no terms version to consent to, and a later visit could not tell that a request was waiting | `GET /v1/sign-up` (`Kernel::signup_status`), with the same caller, limits and refusal log as the request, answers the agency's terms version and the id of the caller's own open request (`open_request`, `null` if none). It closes exactly like a request: an unknown agency, sign-ups off, no single top unit and no terms version all answer `identity.not_member`. A subject already linked there gets `identity.already_linked`. It says nothing else about the agency, and another subject's or a declined request is never "open" | `crates/server/tests/signin.rs` `the_sign_up_screen_reads_the_terms_version_and_the_callers_own_open_request` and `the_sign_up_screen_reads_within_the_attempt_windows_and_logs_each_refusal`; `crates/kernel/src/tests/signup.rs` (two top units: no screen; another issuer: no request); mutations kmob-signup-status-switch, -terms, -subject, -open-only, -linked, -one-top, -window, -log, -issuer | - | enforced |
