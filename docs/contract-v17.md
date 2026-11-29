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

Kept current by later sign-in branches. `fix/signin-nits-2`: documentation only. `fix/signin-nits-3`: one behaviour
change, the `Bearer` scheme is accepted in any letter case (a lower- or upper-case scheme was `auth.missing_token`
before). No route, envelope or reason code changed.
Every answer is the standard error envelope (contract v1, section 3).

| Code | Status | When |
|---|---|---|
| `auth.missing_token` | 401 | No `Authorization` header, or one that is not `Bearer <token>`: the scheme in any letter case (`bearer`, `BEARER`; RFC 7235, 2.1), then exactly one space. RFC 7235 allows one or more spaces; exactly one is a deliberate, fail-closed narrowing (with two, the second is part of the token, which then fails as `auth.invalid_token`). Before `fix/signin-nits-3` only `Bearer` was accepted. |
| `auth.invalid_token` | 401 | Anything else wrong with the token: signature, key id, algorithm, issuer, audience, expiry, `nbf`, a blank `sub`, an ID-token claim, no `jti` or `client_id`; also the provider refusing the token at its userinfo endpoint, or answering for another subject. No detail is given. |
| `field.wrong_type` | 422 | Redeem only: the invitation id in the path is not a uuid (`params.field` is `id`). Answered before any other sign-in check. |
| `auth.tenant_missing` | 400 | `X-Tenant` missing or not one uuid. |
| `auth.bad_subject` | 403 | `X-Acting-For` is not a uuid. |
| `auth.idp_unavailable` | 503, retryable | The provider's key set or userinfo cannot be read; also every redeem on a build without the identity provider. |
| `identity.unknown_account` | 403 | The token's subject has no account: no redeem has created one, in any tenant. (A redeem that fails after the account is written, `identity.already_linked` in a tenant with its own database, can leave one.) |
| `identity.not_member` | 403 | The subject has an account but is nobody in this tenant: no link to a person here, a link to the system principal or to an automation's role, no membership (other than a system role), or no such tenant. On redeem, also an invitation id that does not exist in the tenant, answered like an unknown tenant; a used or withdrawn one is judged after the email (next row). |
| `identity.invitation_email_mismatch` | 403 | The provider's verified email is not the invited one, or there is none. Judged before the invitation's state, so someone else learns nothing more. |
| `identity.invitation_not_open`, `identity.invitation_expired`, `identity.already_linked`, `identity.invitee_out_of_scope` | 409, 409, 409, 403 | The invitee's own redeem, as contract v15 says. |
| `edge.rate_limited` | 429 | Redeem attempts over the limit, `scope` `address` (checked first) or `subject`. |
| `edge.client_address_missing` | 503 | The client-address rule below. |

On redeem, someone who is not the invitee gets the same answer whatever the invitation's **state**: an invitation id
that exists in the tenant answers `identity.invitation_email_mismatch`, open, used, withdrawn or expired alike; only
the invitee, past the email check, learns the state. Existence is not hidden: an id that does not exist in the tenant,
or a tenant that does not exist, answers `identity.not_member` instead. The timing differs too: a missing id is
answered before the provider is asked anything, an existing one only after a round trip to the provider's userinfo
endpoint. So the answer, and its timing, tell an existing invitation id from a missing one. What limits probing for ids
is that invitation ids are random (UUIDv4), together with the per-address and per-subject redeem limits. This is a
deliberate exception to "an answer never varies with hidden data", decided by the owner on 29 Nov 2026 (review of
kernel#42).

**Client-address rule.** The redeem limit keys on the client's address from one header the edge sets, named by
`AP_CLIENT_ADDRESS_HEADER`. Behind Cloudflare that is `CF-Connecting-IP`, and only behind the edge: Cloudflare
replaces any value the client sent, and the origin check (`edge.origin_refused`) refuses requests that did not come
through it. Never `X-Forwarded-For`. The address is the last comma-separated value of the header's last line; it must
parse as an IP address, else the request is refused (`edge.client_address_missing`), never trusted or pooled: missing,
empty, blank, a hostname, `unknown`, an address with a port or in brackets, an IPv6 address with a zone id, an IPv4
address with leading zeros (`010.0.0.1`), a CIDR block. An IPv4-mapped IPv6 address counts as its IPv4 address; other
IPv6 addresses are limited per /64, whatever their spelling (upper case or fully expanded is the same address as the
compressed form). There is no fallback to the peer address.

**Logs.** A refused redeem logs one line, `sign-in refused: <code>`, a path id that is not a uuid included: never the
token, the email, the subject, a header value or the reason's parameters. A build without the identity provider logs
nothing per redeem (each answers `auth.idp_unavailable`; production api builds always sign in with the provider, and
start-up says which way a build signs in). At start-up the api role logs the configured header's name once, lower-case
as HTTP header names are normalised (`sign-in: client address from header cf-connecting-ip`), never a value.
