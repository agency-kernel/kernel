# Findings: fix/signin-nits-4

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| signin-11 | Review of kernel#42 (round 2): the redeem built its own `auth.missing_token` refusal, a copy of the verifier's with no test on the redeem path; the mutation then named signin-bad-id-logged proved only that a non-uuid id is refused, not that the refusal is logged | One constructor, `oidc::missing_token`, for every path that reads `Authorization` (the verifier, the redeem, the closed roles); the log test sends a redeem without the header and one with `Basic x`, each 401 `auth.missing_token` with its log line. Each property has its own mutation: the refusal (`signin-bad-id-refused`) and the log line (`signin-bad-id-log-line`) | `signin.rs` `a_refused_redeem_logs_its_code_and_nothing_else`; mutations `signin-redeem-missing-token`, `signin-bad-id-log-line`, `signin-bad-id-refused`, `signin-authorization-missing-token` (search follows the constructor) | 006 | enforced |
