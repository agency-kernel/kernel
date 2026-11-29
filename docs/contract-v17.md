# Contract v17

- **Status:** frozen by `tools/contract/bump.py` from [contract v16](contract-v16.md) (main's newest: sign-in), on
  branch `fix/signin-walls`. Numbers follow landing order.
- **Frozen files:** `contracts/v17/surface.txt`; `http.json` and `http-modules.json` are v16's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

- `edge.client_address_missing` (503): an invitation redeem (`POST /v1/sign-in/invitations/{id}/redeem`) arrived
  without the client-address header the edge sets (`AP_CLIENT_ADDRESS_HEADER`), or with an empty last value. It is a
  deployment fault, logged by the server; before, such requests all shared one limit window.
- The client address is the last comma-separated value of the header's last line; IPv6 addresses are limited per
  /64. The subject and address limits keep separate bounded windows.
- The api role does not start when `AP_CLIENT_ADDRESS_HEADER` is missing, empty or not a header name.

## Who must follow

- Deployments: set `AP_CLIENT_ADDRESS_HEADER` on the api component. With Cloudflare in front of App Platform use
  `CF-Connecting-IP` (Cloudflare replaces any client value); never `X-Forwarded-For` there, whose last value need not
  be the client's with two proxies in the path ([deploy.md](deploy.md)).
- HTTP clients: nothing to send; a 503 `edge.client_address_missing` is not retryable by the client.
