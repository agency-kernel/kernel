# Contract v15

- **Status:** frozen by `tools/contract/bump.py` from [contract v14](contract-v14.md) (the membership role ceiling,
  the branch this one builds on), on branch `feat/onboarding-identity`. Numbers follow landing order: renumber with
  `tools/contract/bump.py --redo` (from a full clone) if another version lands first.
- **Frozen files:** `contracts/v15/surface.txt`; `http.json` and `http-modules.json` are v14's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: seven reason codes of sign-in identity (`crates/kernel/src/identity.rs`, ADR 006, 018). No route, envelope or
type changed; the kernel gains `account_of`, `sign_in` and `accept_invitation` (not part of `kernel-api`).

- `identity.unknown_account` (403): the identity provider's subject has no account yet (it never redeemed an
  invitation).
- `identity.not_member` (403): the account has no person in this tenant, the person has no membership, or the tenant
  does not exist; also an invitation that does not exist or is not visible (the same answer as an unknown tenant).
- `identity.invitation_not_open` (409): the invitation was already redeemed, withdrawn, or never sent.
- `identity.invitation_expired` (409): the invitation's `expires_at` has passed.
- `identity.invitation_email_mismatch` (403): the provider's verified email is not the invited one, or the provider
  gave no verified email.
- `identity.invitee_out_of_scope` (403): checked when the invitation is created and again when it is redeemed (against
  its creator as of then); any of: the invited person holds no membership inside the invitation's org unit; no
  single membership of the inviter reaches all of the person's memberships (a role ranked at least as high in
  `access.role_order`, managing each membership's unit, scope and children, and every record naming those children);
  a record names the person (provider, author, beneficiary...) outside that membership's scope, or in a table with
  no scope attribute; the person holds a delegation; the person has at least `kernel.memberships_read_max`
  memberships; the person is the system or an automation principal.
- `identity.already_linked` (409): the account already signs in as another person here, or the person already has
  another account here.

The tutoring pack gains the `invitation` entity (generic records and command routes: `invite`, `withdraw`; `redeem`
is module-only).

## Who must follow

- HTTP clients: show the labels of the new codes. Nothing returns them yet over HTTP: the sign-in wiring lands
  separately.
- Pack authors: a pack with an `invitations` table must give it `actor_id`, `org_unit_id`, `email`, `expires_at` and
  exactly one module-only command, the one sign-in runs (checked when the kernel loads the pack).
