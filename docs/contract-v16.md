# Contract v16

- **Status:** frozen by `tools/contract/bump.py` from [contract v15](contract-v15.md) (main's newest: sign-in
  identity), on branch `feat/onboarding-signin`. Numbers follow landing order.
- **Frozen files:** `contracts/v16/surface.txt`; `http.json` and `http-modules.json` are v15's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

- `auth.tenant_missing` (400): a request signed in with the identity provider names no tenant (`X-Tenant` missing or
  not a uuid).
- Sign-in at the edge (`crates/server/src/auth.rs`, ADR 006): with the identity provider, every request carries its
  access token (`Authorization: Bearer`) and `X-Tenant`; the person is the one the kernel maps the token's subject to
  in that tenant. The refusals are part 1's and part 2's codes (`auth.invalid_token`, `auth.idp_unavailable`,
  `identity.unknown_account`, `identity.not_member`).
- `POST /v1/sign-in/invitations/{id}/redeem`: answers `{ "actor": "<uuid>" }`, or the invitation codes of v15. A
  made-up, used or withdrawn invitation answers `identity.not_member`, like an unknown tenant. Attempts are limited
  per signed-in subject and per client address: `edge.rate_limited` (429) with `scope` `subject` or `address`.

## Who must follow

- HTTP clients: send `X-Tenant` with every request once the server signs in with the identity provider (the
  tenant the person chose before login: invitation link, domain, agency code or remembered choice, ADR 006), and
  call the redeem route on first sign-in from an invitation link.
- Deployments: the api role needs `AP_OIDC_ISSUER`, `AP_OIDC_AUDIENCE`, `AP_OIDC_JWKS_URL` and `AP_OIDC_USERINFO_URL`
  (it does not start without them) and `AP_CLIENT_ADDRESS_HEADER`, the header the edge puts the client's address in
  (`CF-Connecting-IP` behind Cloudflare; contract v17 states what happens without it).
- Tests: dev tokens are unchanged under the `testkit` feature.
