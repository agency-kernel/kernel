# Contract v11

- **Status:** frozen by `tools/contract/bump.py` from [contract v10](contract-v10.md) (main's newest: bulk commands), on branch `feat/oidc-verifier`.
  Shares the pending version with any pull request landing in the same batch; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v11/surface.txt`; `http.json` and `http-modules.json` are v10's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one reason code, no route, envelope or type changed.

- `auth.idp_unavailable` (503, retryable): the identity provider's signing keys could not be fetched and no fresh copy
  is cached, so a sign-in token cannot be verified (`crates/server/src/oidc.rs`, ADR 006). Nothing returns it yet:
  the verifier is not wired into the request path until the sign-in wiring lands.

## Who must follow

- HTTP clients: treat `auth.idp_unavailable` like other retryable 503s (retry with backoff, then show the label).
- Nobody else: modules and packs see no change.
