# 006. Zitadel for identity

- **Status:** accepted, confirmed by spike S7 (26 Nov 2026, 18/18 tests; [results](../../spikes/s7-identity/RESULTS.md))
- **Date:** 2026-11-26

## Context

Agencies need SSO, MFA, passkeys, branded logins and their own organisations. Building auth is a security risk.

## Decision

Zitadel as the identity provider, one organisation per tenant, per-org branding and login policy. A global Account links to one Party per tenant (see 018).

**Revised 26 Nov 2026 (configuration audit):** "one organisation per tenant" conflicted with one Account in several
agencies. Now:
- **Personal accounts** (families, freelancers, people in several agencies) live in **one platform organisation**.
  Agency membership is a Party + Membership in our database, never an identity-provider organisation.
- **Agency-owned organisations** only for agencies that bring their own SSO or login policy for their staff
  (federation); their staff accounts still link to Parties the same way.
- **Tenant discovery before login:** invitation link, custom domain, agency code or remembered choice decides the
  branding and the tenant; a signed-in person with several agencies gets a switcher. Push tokens, inbox and
  sessions are per (account, tenant).
- **One contact, one person** (k-contact-unique). A blueprint names a person's contact fields and the setting that says
  which are unique (`unique_contacts`, kernel `contacts`). A write is refused when the writer sees the contact on someone
  else, a guardian and their children apart. Held by someone they do not see, it is kept with the answer a free one gets:
  a refusal there would tell that this person exists. So an entered contact proves nothing by itself. Its person proves it
  with a code sent to it (`unique_contacts.proven`, kernel `contact_codes`; the sign-up's codes, never a second kind), on
  their own record only: staff do not do it for them. A second holder is refused there, with the answer of a wrong code.
  The proof is a time the kernel alone writes, and a change of the contact or of the record's account, whoever makes it,
  ends it. A record taken from the account it names is checked for every contact it holds: it no longer shares with that
  family. Each contact checked reads the agency's people once, without an index.
- **Login identifiers are not contact points.** Messaging uses only verified ContactPoints; a Party with none (a
  child) is reached through a guardian Relationship or not at all. A fitness function forbids messaging code from
  reading login fields (synthetic login emails for phone-only or child accounts must never receive mail).

## Alternatives considered

- Keycloak: mature, heavier to operate and brand.
- Own auth: never.

## Consequences

- Zitadel state is part of backup and disaster recovery plans.

## Amendments from spike S7 (26 Nov 2026)

1. **Login branding:** the pre-login shell carries the tenant's branding. Zitadel pages show the platform's branding
   for personal-account tenants, and the agency's own for agency-owned organisations. Per-tenant branding of the
   credential step needs our own login UI on Zitadel's session API: decide before UI work.
2. **Email per user:** Zitadel requires one. Phone-only and child accounts get a synthetic `.invalid` login email,
   never a contact point. Zitadel's own notifications for them go by SMS or are off.
3. **Session tokens and revocation:** session tokens are kernel-signed, stateless, short (target 5 min) and carry
   `(kind, ten, acc, pty, act_for, rec, org, uexp)`. The exchange is the revocation point; refresh and the tenant
   switcher repeat it in full. No session or derived token (profile, guest) outlives its parent or the upstream
   token. Profile and guest principals are scoped by database policy, not only by routes. Refusals use reason codes.
4. **Agency SSO onboarding:** keep Zitadel's deny list for private networks; add a narrow exception only for an
   agency whose identity provider is private. Onboarding tests the connection through the v2 intent API.
5. **Login V2 or our own login UI** before production; v1 was used only to keep the spike small.

## Amendment: platform operators (21 Dec 2026, ADR 029)

Platform operators are accounts of a separate identity project, not of the platform organisation that holds personal
accounts, and never members of a tenant. The operator project has its own application, so its tokens carry their own
audience (`AP_OIDC_OPERATOR_AUDIENCE`); the tenant token check requires the tenant audience (`AP_OIDC_AUDIENCE`) and so
refuses an operator token, and the operator check refuses every tenant token. The two audiences must differ.
Personal accounts, agency-owned organisations and tenant discovery are unchanged.

## Amendment: API only, never patched, forked or linked (27 Nov 2026)

**Decision.** The identity server (Zitadel, AGPL-3.0-only) is used through its API only. It is never patched, forked,
vendored or linked into our code. We run the official upstream image, unchanged, as a separate service.

**Allowed:**
- Calls to its public APIs: OIDC and OAuth endpoints, the v2 HTTP/gRPC APIs (users, sessions, organisations,
  intents, settings), with our own clients or the separately licensed SDKs and API definitions (`proto/` Apache-2.0,
  the client packages MIT).
- Configuration: environment variables, mounted config files, and everything set through the API or the console
  (branding, login and password policy, identity providers, actions as configured, SMS and email providers).
- Our own login screens on our side, built on its session API (amendment 5 above), and the separately published
  login app, which is MIT: we may run it as published or build our own.
- Pinning and upgrading the official image tag, or running the official release binary unchanged, downloaded from
  the upstream release page and checked against its published checksum (spike S9 does this).

**Forbidden:**
- Patching or forking the server, or building an image from modified sources.
- Deriving an image from the official one (a Dockerfile `FROM` it): configure it, do not rebuild it.
- Vendoring its source, adding it as a git submodule, or depending on the server repository as a source dependency
  (Go module, Cargo git dependency, npm `github:` dependency).
- Linking its code into ours, including importing the server's Go packages.

**Why.** AGPL section 13: a *modified* version that users reach over the network must be offered to every such user as
complete corresponding source. Our users reach the identity server on every login. Running it unmodified, behind its
API, leaves us nothing to offer. One patch, a derived image or linked code would make the hosted platform carry that
obligation, and with linked code it could reach our own code too. The same rule holds for every AGPL service we might
run (Lago and Unleash are planned, [licences.md](../licences.md) rule 3). **Counsel** confirms the position before
the first sale ([counsel checklist](../licences.md#counsel-checklist), item 1).

**Check.** Check 5 of the licence gate (`tools/licences/gate.py --api-only`, configured by `[[api_only]]` in
`tools/licences/gate.toml`) reads every tracked file and fails on:
- a repository or registry path, under any owner and on any host, whose name contains the service name (`zitadel`):
  a source dependency, Go module, submodule, git remote, fork under another owner, source archive or self-built
  image. Also npm-style `github:owner/name` dependencies. Allowed: an official image (any tag or digest) and, for the
  service's own source repository, exactly `releases/download/<tag>/<asset>` with no `..` and nothing after the
  asset.
- an image named by key (`image`, `repository` and similar, in compose, Helm values, Kubernetes or JSON) that names
  the service and is not official;
- a `docker`, `podman`, `buildah` or `nerdctl` command that builds, tags, commits, imports or pushes an image naming
  the service;
- a Dockerfile `FROM`, `COPY --from` or `--mount=from` of such an image, official or not (a derived image), with
  `ARG` defaults resolved. A base image that cannot be resolved from the file fails when the file names the service;
- AGPL licence text or an AGPL SPDX header in any tracked file that is not exempt;
- a binary file containing the service name or AGPL licence text; a tar, zip or gzip archive whose member names or
  contents do; and any archive format the gate cannot read.

Exempt are only `docs/**/*.md` and files named one by one in `api_only_exempt` (today only `gate.toml`, which names
the repository to configure the check). A glob must start with `docs/` and end with `.md`, and `*` stays inside one
directory, so a `LICENSE.md` next to vendored code is still scanned. An empty `[[api_only]]` list fails.

`tools/licences/selftest.py --api-only` has 33 planted broken cases and two clean cases, all built in throw-away
repositories with the real `gate.toml`. The gate must fail on each planted case, for the expected reason. It must pass
on the clean cases: the official image in compose and Helm, the release binary, an API URL, an npm client package
from the registry, an unrelated multi-stage Dockerfile and a document naming the upstream repository; and an SDK
repository listed under `allowed_repos` (the same import fails while it is not listed). Removing the `[[api_only]]`
entry makes 27 of the 35 cases fail. CI (`ci.yml`) runs both on every change, because a vendored copy
can arrive without touching a manifest. The full licence gate runs the check too. Another AGPL service is covered by
adding an `[[api_only]]` entry for it.

**Limits of the check.** It is a heuristic over the tracked tree. It does not prove that no vendored copy exists:
- a copy renamed so that no path, member name or content contains the service name or AGPL text passes;
- an image name assembled at run time (`$REGISTRY/$NAME`) or given only through a variable outside a Dockerfile, and
  a build argument set outside the repository, are not resolved;
- an image built elsewhere and pushed under an official-looking name, or a patched build behind the official tag in a
  private registry, is outside the repository;
- a separate upstream repository whose name contains the service name (an SDK) fails until it is listed under
  `allowed_repos` with its licence in the register.

The review of each branch and the deployment configuration remain the controls for these.

## Implementation: sign-in in the platform (28 Nov 2026)

- The api role verifies the identity provider's access tokens itself (`crates/server/src/oidc.rs`: RS256 against
  the published key set, declared issuer and audience; no ID tokens) and maps the subject to an Account, the
  Account to the tenant's Party, the Party to its memberships (`crates/kernel/src/identity.rs`). The tenant is the
  one the client names (`X-Tenant`), checked against that mapping, never taken on its word.
- First sign-in is an invitation: staff send it with a pack command; it is redeemed once, before it expires, by the
  account whose verified email (the provider's userinfo) is the invited one.
- **Interim, against amendment 3:** until the kernel-signed session token and its exchange exist, every request
  carries the upstream access token and is mapped again. Revocation therefore follows the upstream token's lifetime
  and the key cache, and each request costs one mapping read. The exchange replaces this without changing the
  mapping.
- Dev tokens (HS256, a key made at start-up) exist only in `testkit` builds.

## Amendment: a child added by their guardian (24 Dec 2026, f-guardian-child)

- A guardian adds their own child (`POST /v1/children`, `Kernel::add_child`): a signed-in member acting for themself
  names one of their own memberships whose role carries guardian authority (`access.children_roles`), one they hold at
  its org unit now (an ended role adds no child). In one unit of work the kernel mints the child's actor, gives it a
  membership in the pack's `identity.child_role` at that membership's unit (no scope, no children), lists it in the
  guardian membership's `children` (`records.membership_children_max` holds), and trails both writes with the
  caller's context. Then the child's record is created as the caller, under the pack's policies and rules, with the
  `actor_id` the kernel sets. Any refusal leaves no actor, membership or link.
- A caller who names no membership (a page that offers no choice, 26 Dec 2026) gets their own live guardian
  membership: the one at the org unit the child's record names, else the first they hold. A record that names no unit
  (left out, or null) gets that membership's; one it names is never changed. It is locked and checked like one they
  name, and only that one is tried: when it is full or ends at that moment the caller is refused, and may name another.
- The child gets no account and no login email: they are reached only through the guardian (Decision, child
  accounts), and nobody signs in as them until an account is linked by the usual means.
- Off unless the pack names `identity.child_role` (empty answers `identity.not_member`, as an agency that takes no
  sign-ups). The kernel writes that membership itself, outside the record rules, so the role is checked at load: a
  role of `access.role_order` ranked below every guardian role (`check_child_role`), never a guardian's or a staff
  role. Someone else's membership, one without guardian authority, a delegate or someone acting for another
  gets `identity.not_guardian`.

## Amendment: a family code (24 Dec 2026, f-family-code)

- Staff hand a family a 6-digit code that links a guardian to a person the agency already knows
  (`POST /v1/records/{entity}/{id}/family-code`, `Kernel::issue_family_code`): only someone who may `edit` that
  record, only for a table guardians read (`access.guardian_view`), and only once the record names its person (who
  may be linked is the pack's rule, so the kernel mints no person here), and only for a person the issuer reaches
  wholly, as listing them as a child directly needs (`membership.beyond_reach`); at use the issuer must still reach
  them, or the code is void. The code is answered once. Only its hash is
  kept, with its expiry (`identity.family_code_ttl_seconds`); it is never trailed or sent through the outbox. A new
  code for the same person closes the open one.
- A guardian uses it (`POST /v1/family-codes/use`, `Kernel::use_family_code`) with one of their own guardian
  memberships, under the same checks as adding a child (their own, a role that carries guardian authority, live now,
  acting for themself). A code unknown, expired, used, held twice, naming the guardian themself or issued by them
  (no self-grant: staff who are also a parent there) is `identity.code_invalid`. So is a code whose link no longer
  holds: the code keeps the record it was issued for, which must still name the person, and the person must still
  hold a live membership. A right one is used up and the person is listed in that membership's `children`
  (`records.membership_children_max` holds), trailed as the guardian's write.
- Six digits are guessable at scale, so every try counts, the refused ones too: at most
  `identity.family_code_tries_per_hour` per caller, over all their guardian memberships (`identity.code_limit`),
  counted under an advisory lock on the caller. One person holds at most one open code (an advisory lock on the
  person orders the issues, and a unique index on open codes holds the rule in the database).
  - How guessable this is: a try matches any open code of the agency. With 6 digits, 5 tries an hour per caller (840
    a week) and 100 open codes, one caller has about an 8% chance a week of linking an unknown child (17% at 10 tries
    an hour). Any such link is trailed and seen by staff, who can undo it. The digit count is the owner's choice
    (asked 26 Dec); 8 digits make it about 0.08%.
- Codes are found by their kept form, so it is the same for every row of an agency. It is an HMAC-SHA256 under the
  deployment's key (`AP_FAMILY_CODE_KEY`, 32 bytes, never in the database): a plain hash of six digits reverses in
  moments from a dump or a backup, a keyed one needs the key too. Without the key family codes are off
  (`identity.family_codes_off`, 503). Changing the key voids the open codes, which expire anyway.

## Amendment: inviting someone from their record (26 Dec 2026, f-invites-email)

- Staff invite a person the agency has a record of with one call (`POST /v1/people/{id}/invite`,
  `Kernel::invite_person`): the role, the record's user id, the invitation and its message in one unit of work. Each part
  is written as the caller, under the checks it has alone (the pack's policies and rules, `reach`, `check_invitee`), so
  nobody may do more than before. A refusal leaves nothing behind.
- The user id is made by the kernel and the address is the record's own `email`; a body that names a user id is
  refused.
- The inviter confirms the address: the page shows it and the call sends it back. When the record holds another one by
  then, the call is `identity.invitee_email_changed` and writes nothing. Whoever may edit a record may have less right
  than the inviter (a site's coordinator and the record of an agency manager), and would otherwise choose where that
  invitation goes and sign in as that person.
- Someone who has a user id or the role already keeps it.
- A person who already signs in is `identity.already_linked`, and one with an open invitation is
  `identity.invitation_open` (it is sent again, or withdrawn first when the address was wrong). Only a caller who could
  have invited them is told; anyone else gets the same answer whatever that person's state, and the answer for an
  unknown id when they may not see them.

## Amendment: what an invitation's link shows before the sign-in (26 Dec 2026, k-page-invitation)

- `GET /v1/sign-in/invitations/{id}?round=` answers a signed-out person (no token, `X-Tenant`) the name of the unit that
  invites, the invitee's role codes there and the end; never an address, nor the name of the invitee or of staff.
- It runs the redeem and undoes it (`Kernel::shown_invitation`), so a link is shown exactly when it would sign its
  invitee in. Any other link gets one answer, `identity.invitation_unusable`: unknown, used, expired, withdrawn,
  replaced, another agency's, no longer vouched for, or for someone whose access is closed. The invitee learns which only
  by signing in.
- The answer is the same, its time is not: a link that existed takes longer to refuse than one that never did. Accepted:
  it tells only someone who already holds a random id.
- Whoever holds the link reads this. Its id is random, and attempts are limited per client address, in the redeem's own
  window (`identity.redeem_per_minute_address`).

## Amendment: a person someone brings in (27 Dec 2026, k-tutor-creates-pupil)

A tutor adds a pupil they meet at their own in-person session, in one step (`POST /v1/occurrences/{id}/pupils`). The
pupil has no account yet; the session's participation needs a user id. So a batch may hold `Write::Person`:
- The record is created as the caller, with no person, and the pack's access rules and rules judge it as any create
  (`tutor-adds-pupil` refuses `resource has actor`: no account of someone's).
- Then the kernel's own writes mint the person's id, give it a membership in the one role the record's kind carries
  (`person_status.roles`) at the record's unit, and make it the record's person. The record's unit is the one the write
  names, where the caller holds a role, so the membership and the record are at the same place by construction.
- The batch names the person with an id of its own choosing, which is never stored: later writes that hold it get the
  minted id in its place. A caller-chosen id could be an account of another agency, which a tenant's read cannot tell.
- Acting for someone, nobody brings anyone in.
- `access.same_person` (`first_name`, `last_name` here): a record of that kind the caller reads, as a record read
  judges it (its view, or its summary such as a guardian's child), with the same values, trimmed and without case,
  refuses it as `identity.same_person`.
- One they do not read refuses it too when it sits at that same site, as `identity.same_name_here` (owner decision,
  29 Dec 2026): otherwise the pupil gets a second record. This is a bounded exception to lesson ia-1, which keeps a
  record someone does not read from changing an answer. The refusal says that the name exists there, and nothing else:
  no id, no detail, nothing of a match at another site, which is not looked for. It is asked once the create is
  allowed, so only someone who may add a pupil at the site can learn it, one name at a time.
  Its limits:
  - archived records count too, so a pupil who left is found again, not entered twice;
  - the name is looked for as typed and as the agency stores it. Where surnames are kept short, two people whose short
    names are equal refuse each other, and the staff of the site decide;
  - a preview (`dry_run`) answers the same, so a name can be asked without writing anything;
  - two adds at the same moment are not held against each other: both may pass.

## Amendment: a sign-up opened at once (28 Dec 2026, f-self-signup)

- An agency may let a request of some types in without a coordinator's accept: config `identity.signup_opens` lists
  the request types (values of the sign-up blueprint's `open.by` field, `account_type` in the tutoring pack); empty,
  the default, keeps every request waiting. What an opened request creates is the pack's, in the sign-up blueprint's
  `open` block: the requester's own record (`entity`, its `actor` field), how the request fills it (`fields`), its
  fixed values (`set`, and per type `types.<t>.set`) and the membership role of each type.
- In the request's own unit of work (`Kernel::request_signup`, kernel `identity::signup_open`) the kernel mints the
  requester's user id, gives it a membership in the type's role at the request's unit (the agency's top unit; no scope,
  no children), creates their record as the pack's declared opening principal (`open.run_as`, never the identity
  callback, which other webhooks share) under the pack's policies and rules, links their sign-in and runs the pack's
  accept command so the request reads as approved for that person. Any refusal, the record's rules included, leaves no
  request, person, membership or link. For a tenant with its own database the shared account row is written first, on
  its own connection (lesson id-5): a refusal leaves that row, which belongs to no tenant and is reused by the same
  sign-in. `POST /v1/sign-up` answers `opened: true` when the requester is in; they sign in at once.
- A requester the agency already has on file is not let in at once: when another person holds a contact the new
  record would carry (the fields of its `unique_contacts`, whatever the agency keeps unique), the request waits for a
  coordinator, who links it to that person, as without `signup_opens`. Never refused (nobody would hear of it) nor a
  second person without the first's pairs and children. Asked under the contact's lock, after which the link is
  checked again, so the second of two requests sent at once answers `identity.already_linked` (a tenant with its own
  database keeps accounts outside the unit: there it waits too).
- The membership is the kernel's own write, outside the record rules, so a type's role is checked at load and on every
  open (`check_signup_open`, as the order and the admin roles keep a platform level): a role the pack lists in
  `identity.signup_roles` (pack only; a staff role ranked below an admin role is still staff), of `access.role_order`
  and ranked below every role of `admin.roles`. Only the sign-up table may carry `open`. The pack's policies are a
  second wall: the opening principal creates only a pre-registered
  guardian or tutor (`signup-opens-person`), reads only their memberships of those roles and the agency's units, and
  edits a request only to approve it.
- The tutoring pack opens a parent as a pre-registered guardian and a tutor as a pre-registered tutor whose track is
  their mode, so their onboarding journey starts (ADR 032). The request now carries the requester's first and last
  names; a request a coordinator accepts may go without them.
- Password and Google sign-in stay the identity server's: its login and password policy and its identity providers are
  configured through its console or API (amendment of 27 Nov 2026), never in the kernel. The steps are in
  [the deploy notes](../deploy.md) (sign-up with a password or Google).

## How it is enforced or revisited

Login flows covered by E2E on golden tenants. API-only use: licence gate check 5 (amendment of 27 Nov 2026).
