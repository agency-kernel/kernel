# Contract v17

- **Status:** frozen by `tools/contract/bump.py` from [contract v16](contract-v16.md) (main's newest: sign-in), on
  branch `fix/signin-walls`. Numbers follow landing order.
- **Frozen files:** `contracts/v17/surface.txt`; `http.json` and `http-modules.json` are v16's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

- `edge.client_address_missing` (503): an invitation redeem (`POST /v1/sign-in/invitations/{id}/redeem`) arrived
  without the client-address header the edge sets (`AP_CLIENT_ADDRESS_HEADER`), or with a last value that is empty or
  not an IP address (since `fix/signin-nits`). It is a deployment fault, logged by the server; before, such requests
  all shared one limit window.
- The client address is the last comma-separated value of the header's last line; IPv6 addresses are limited per
  /64. The subject and address limits keep separate bounded windows.
- The api role does not start when `AP_CLIENT_ADDRESS_HEADER` is missing, empty or not a header name.

## Who must follow

- Deployments: set `AP_CLIENT_ADDRESS_HEADER` on the api component. With Cloudflare in front of App Platform use
  `CF-Connecting-IP` (Cloudflare replaces any client value); never `X-Forwarded-For` there, whose last value need not
  be the client's with two proxies in the path ([deploy.md](deploy.md)).
- HTTP clients: nothing to send; a 503 `edge.client_address_missing` is not retryable by the client.

## Sign-in answers

Kept current by later sign-in branches (`fix/signin-nits-2`, documentation only: no route, envelope or code changed).
Every answer is the standard error envelope (contract v1, section 3).

| Code | Status | When |
|---|---|---|
| `auth.missing_token` | 401 | No `Authorization` header, or one that is not `Bearer <token>` (the scheme is matched exactly, one space). |
| `auth.invalid_token` | 401 | Anything else wrong with the token: signature, key id, algorithm, issuer, audience, expiry, `nbf`, a blank `sub`, an ID-token claim, no `jti` or `client_id`; also the provider refusing the token at its userinfo endpoint, or answering for another subject. No detail is given. |
| `auth.tenant_missing` | 400 | `X-Tenant` missing or not one uuid. |
| `auth.bad_subject` | 403 | `X-Acting-For` is not a uuid. |
| `auth.idp_unavailable` | 503, retryable | The provider's key set or userinfo cannot be read; also every redeem on a build without the identity provider. |
| `identity.unknown_account`, `identity.not_member` | 403 | The token's subject is nobody in that tenant (no account yet, or no membership there, or no such tenant). An invitation id that does not exist in the tenant answers `identity.not_member`, like an unknown tenant; a used or withdrawn one is judged after the email (next row). |
| `identity.invitation_email_mismatch` | 403 | The provider's verified email is not the invited one, or there is none. Judged before the invitation's state, so someone else learns nothing more. |
| `identity.invitation_not_open`, `identity.invitation_expired`, `identity.already_linked`, `identity.invitee_out_of_scope` | 409, 409, 409, 403 | The invitee's own redeem, as contract v15 says. |
| `edge.rate_limited` | 429 | Redeem attempts over the limit, `scope` `address` (checked first) or `subject`. |
| `edge.client_address_missing` | 503 | The client-address rule below. |

The same codes answer a person who does not exist and one who is refused: the server never tells them apart.

**Client-address rule.** The redeem limit keys on the client's address from one header the edge sets, named by
`AP_CLIENT_ADDRESS_HEADER`. Behind Cloudflare that is `CF-Connecting-IP`, and only behind the edge: Cloudflare
replaces any value the client sent, and the origin check (`edge.origin_refused`) refuses requests that did not come
through it. Never `X-Forwarded-For`. The address is the last comma-separated value of the header's last line; it must
parse as an IP address, else the request is refused (`edge.client_address_missing`), never trusted or pooled: missing,
empty, blank, a hostname, `unknown`, an address with a port or in brackets, a CIDR block. An IPv4-mapped IPv6 address
counts as its IPv4 address; other IPv6 addresses are limited per /64. There is no fallback to the peer address.

**Logs.** A refused redeem logs one line, `sign-in refused: <code>`: never the token, the email, the subject, a header
value or the reason's parameters.
