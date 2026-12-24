# Contract vnext

Frozen by the merge queue from v100 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Signed messages from outside providers (k-inbound-signed): `POST /v1/inbound/{tenant}/{source}`. No token: the
  provider's signature over the raw body is checked with the agency's own secret. It answers
  `{ "status": "handled" | "repeated" | "ignored" }`. New refusal codes: `inbound.refused` (401, the one answer for
  everything that is not a genuine, fresh message of a connected provider), `inbound.too_large` (413) and
  `inbound.malformed` (422). New config keys: `inbound.providers`, `inbound.simulator_secret` (secret),
  `inbound.window_seconds`, `inbound.body_max_bytes` and `inbound.refused_per_minute_address`.
- `kernel-api` gains the module `inbound`: `InboundMessage`, the port `InboundHandler` and `Received`. A provider's
  signature check is an `adapter_inbound::InboundVerifier`, outside the contract.

## Who must follow

Nobody today: no provider message is accepted until an agency lists a provider, and the only one offered is the
simulated one (its key is `inbound.simulator_secret`).
