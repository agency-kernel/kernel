# Findings: fix/identity-sweep

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| identity-sweep-1 | Sweep of the identity follow-ups from older reviews: most were already closed on main (tenant-wide policy publish, no person literal in policies, the unscoped `records_inside` parameters, the memberships cap under the list cap, system and automation principals refused as invitees and at sign-in, invitation state judged after the email, the client-address rules). Still open: dev tokens built their own `auth.missing_token`; nothing failed if the handler turned the edge's refused sign-in (`SignedIn` holding an error) into a context; the client-address table did not show upper-case or expanded IPv6, upper-case mapped IPv4 or leading-zero IPv4 | Every path that reads `Authorization` uses `oidc::missing_token`, dev tokens included. A refusal the edge computed stays a refusal for the handler (`SignedIn::with_acting_for` returns the error). Upper-case and expanded IPv6 key as the compressed form; leading-zero octets are no address (`edge.client_address_missing`) | `signin.rs` `only_the_providers_tokens_sign_in`; unit `auth::tests::client_address_header_table`; mutations `signin-edge-refusal-kept`, `signin-dev-scheme-any-case` (search follows the constructor) | 006, 026 | enforced |

## Left open (owned by another lane)

- **Shrinking a guardian membership** (review item 3). Every membership a user writes is checked before and after the
  change (`Kernel::check_membership_write`), and the before row includes the children's records check
  (`reach::records_inside`). So a site coordinator cannot remove a child from a guardian membership once that child
  is named outside the coordinator's scope. The fix: when the after row only removes access (same actor, role and
  unit; scope and children subsets of the before row), judge the before row without the children's records check. The
  after row stays fully checked. Both call sites must change together, the update (`crates/kernel/src/records.rs`,
  `s_update`) and the command (`crates/kernel/src/lifecycle.rs`), or the two paths disagree. `records.rs` belongs to
  the planning-perf lane, so neither is changed here.
- **`check_new_invitation` before the Cedar create condition** (records nit): in `crates/kernel/src/records.rs`, same
  owner. Not changed here.
