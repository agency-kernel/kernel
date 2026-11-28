# S7 results: identity

Status: **passed, 18 of 18 tests** (26 Nov 2026): the 7 flows plus 11 tests added after the independent review, from a
clean slate on the shared runner. Every review test was also run against the pre-fix code and failed there
(see "Review fixes").
Decision record: [ADR 006](../../docs/decisions/006-zitadel-identity.md). Verdict at the end: **confirm, with five
amendments**.

## Setup

- Zitadel **v4.20.6** (latest release on 25 Nov 2026, AGPL-3.0), built-in hosted login (v1,
  `ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_REQUIRED=false`), Postgres **17.10**, mock agency SSO
  `mock-oauth2-server` **7.0.1**, token-exchange service on Node 24.11 (`jose` 6.2.18, `pg` 8.23.1), Playwright
  **1.65.1** headless Chromium. Caps: Zitadel 1.5 CPU / 768 MB, Postgres 1 CPU / 512 MB.
- Organisations: `platform` (personal accounts, first instance org) and `bright-care` (agency-owned, federated to the
  mock SSO, login policy "external IdP only"). One project + one PKCE app (JWT access tokens) in the platform org.
- Tenants in the kernel: `alpha` (custom domain, personal accounts), `cadence` (agency code only), `bright` (own SSO,
  custom domain, `sso_required`). Accounts: one in alpha + cadence, a parent with two children (alpha), an invitee,
  a phone-only account (cadence), an SSO staff member (bright).
- Session token TTL in the spike: 15 s (so revocation is measured inside the test). One test lowers Zitadel's access
  token lifetime to 8 s through the admin API and restores it afterwards.

## Flows

| Flow | What was checked | Result |
|---|---|---|
| (a) one account, two agencies | Neutral login lists both tenants (switcher), no session before a choice; browser switcher and mobile `/exchange` give one token per tenant (same account, different Party and session id); lists hold only that tenant's rows (RLS through `tenantTx`); another tenant's record id → `record.not_found`; `X-Tenant` header ignored (a regression guard only: the service never reads it); tampered token → `session.invalid`; SSO tenant → `tenant.sso_required`; unknown tenant → `tenant.not_found`; bad Zitadel token → `identity.token_invalid` | **pass** |
| (b) agency SSO | Custom domain shows Bright branding; Zitadel sends straight to the agency IdP (no Zitadel page), staff logs in there, account is in the agency-owned org, pre-provisioned IdP link → session for the `bright` Party; same account in `alpha` → `tenant.no_membership` | **pass** |
| (c) discovery + branding | Invitation link on the neutral host → alpha branding before login, login links the account to the invited Party; second account on the same link → `409 invitation.used`; custom domain, agency code, remembered choice (cookie set by the last login), unknown code → `tenant.not_found`, none → neutral. Hosted login: platform org branding for personal-account tenants; agency org branding served for its pages | **pass** (see finding 1) |
| (d) profile session | 4 wrong PINs → `profile.pin_invalid` with `remaining` 4..1, 5th → `423 profile.locked`, right PIN after lock still locked; parent session and refresh unaffected; other child opens (`kind=profile`, `acc`=parent, `pty`=parent, `act_for`=child); profile token cannot open profiles, mint guests or message; non-guardian → `profile.not_guardian`; a seeded alpha guardian row whose guardian is a cadence Party is invisible to the cadence session (RLS); PIN never in a token. Isolation: see `fix 3` | **pass** |
| (e) guest | Coordinator mints a guest for one record (`acc`/`pty` null, `rec` set); that record opens, another record and lists → `guest.out_of_scope`, messaging → `principal.kind_not_allowed`; forged `rec` → `session.invalid`; tutor → `guest.not_allowed`; other tenant's record → `record.not_found`; TTL over 600 s → `guest.ttl_too_long`; after 4 s → `session.expired` | **pass** |
| (f) revocation | Membership end-dated → next exchange `403 membership.ended {ended_at}`, refresh refused the same way, other agency unaffected; existing session valid until expiry, then `session.expired` | **pass** |
| (g) phone-only | Zitadel refuses a human user without email, so the account carries a synthetic `@login.accounts.invalid` login email (visible in userinfo); messaging for that Party: email → `422 messaging.no_contact_point`, SMS → the verified phone ContactPoint; a child without contact points → guardian's email, no SMS → refused; fitness check: messaging imports nothing from identity and no module but identity names the IdP | **pass** |

## Review fixes (independent review, 26 Nov)

Each finding was fixed for the whole class (rule logged in `docs/lessons.md`), with a test that failed on the code
before the fix. Pre-fix run: tx sources of the first S7 commit (its schema plus the new `records.party_id` column,
and its callback exposing the ID token as the test needs), new seed and tests: **7 passed (the flows), 11 failed (every
review test)**. Post-fix run: 18 of 18.

| Finding | Fix (generic) | Test | Pre-fix result | Lesson |
|---|---|---|---|---|
| 1. Refresh only re-checked the membership | Refresh calls the same `exchange()` as the first exchange (upstream expiry, SSO organisation, account link, membership); the session carries `org` and `uexp` | `fix 1a` (link removed → refresh and exchange `tenant.no_membership`), `fix 1b + 2` | 1a failed at the unlink hook, added with the fix (the old refresh had no link check); 1b: no `uexp` | S8 |
| 2. Browser upstream map never expired | Stores the verified account (not the raw token) with its upstream expiry; refused after expiry (`identity.upstream_expired`) or idle timeout (`session.idle_timeout`, declared config, 30 min); swept every minute | `fix 1b + 2`: `/switch` after the upstream token expired → 401 `identity.upstream_expired` | failed (no `uexp`; `/switch` still minted) | S8 |
| 3. Profile tokens read the whole tenant | Restrictive RLS policies on every tenant table: a profile sees only rows about its acting-for Party, a guest only its one record (`app.record_id`) | `fix 3`: profile sees only its Party and its records, not the sibling's or the parent's; the parent still does | failed (all 12 tenant parties listed) | S9 |
| 4. Profile open skipped membership; derived tokens could outlive their parent | Profile open re-checks the parent membership; `issue()` caps every token at `min(now + ttl, notAfter, uexp)` | `fix 4a` (profile and guest exp ≤ parent exp), `fix 4b` (membership ended → `membership.ended`) | both failed | S8 |
| 5. Login CSRF | `state` bound to an HttpOnly pre-login cookie nonce (`Path=/callback`, 10 min), compared in constant time; state single use | `fix 5` | failed (callback ran without the cookie) | S10 |
| 6. Loose upstream verification | RS256 only, our client as audience and `client_id`, `jti` present, no ID-token claims, non-empty sub and org | `fix 6`: the ID token of the same login is refused | failed (ID token exchanged, 200) | S14 |
| 7. Invitation burnt by a wrong-organisation account; 500 when already linked | Checks run before the invitation is used; `invitation.already_member`; mobile `POST /invitations/accept` | `fix 7`, `fix 7 (positive)` | failed (no accept route in the old code; its browser path linked before checking) | S15 |
| 8. Vacuous tests | Cross-tenant guardian row seeded; X-Tenant test labelled a regression guard | flow (d), flow (a) | n/a (test quality) | S13 |
| 9. Messaging resolution open, input unchecked | Self, guardian with legal authority, or a configured staff role (interim until the Cedar policy); uuid and channel validated → 400 `request.invalid` | `fix 9` | failed (a tutor resolved another Party) | S16 |
| 10. Upstream token in the callback page | Kept, marked spike-only in the code; the ID token is exposed the same way for `fix 6` | n/a | n/a | — |
| Rule 2 (no hard-coding) | Role and relationship-type names (`guardian_of`, guest-minting and messaging staff roles) moved to declared config keys | `fix H1`: source scan of the service for seeded role and relationship names outside the config registry | failed (`'guardian_of'` in messaging) | H1 |

### Revocation, per token kind

| Token | Ended membership | Unlinked account | Upstream token expired | How fast |
|---|---|---|---|---|
| Account session (`/exchange`, `/refresh`) | refused (`membership.ended`) | refused (`tenant.no_membership`) | refused; the session never outlives the upstream token (exp capped at `uexp`) | next exchange or refresh at once; a live session within its TTL (14.2 s for 15 s) |
| Browser switcher (`/switch`) | refused (same `exchange()`) | refused | refused (`identity.upstream_expired`); idle timeout 30 min | at once |
| Profile session | no new profile (`membership.ended`) | no new parent session, so no profile | exp ≤ parent exp ≤ `uexp` | within the parent's remaining lifetime |
| Guest token | minting needs an active configured role | no session, no mint | exp ≤ minting session exp | within the minting session's remaining lifetime |

## Numbers (clean-slate runs on the shared runner)

| Measure | Result |
|---|---|
| `run.sh all` from nothing (images cached): build, Zitadel first init, setup, 7 flows | **87 s** (first version) |
| Zitadel `start-from-init` to ready (fresh database) | **8.6–9.4 s** (47.7 s once, while the shared lock was held by other jobs) |
| Setup through the API (orgs, project, app, branding, IdP, policies, 5 users, kernel seed) | 4–16 s |
| Password login through the hosted login, end to end (click → app session) | 1.3–1.8 s |
| Federated SSO login (agency IdP, Zitadel page skipped) | 0.5 s (2.3 s first run, cold JIT) |
| `/exchange` (JWKS-verified Zitadel JWT → session, 200 sequential calls) | **3.5–4.3 ms p50, 6.3–8.5 ms p95**, 31–47 ms max |
| Revocation: membership ended → existing session refused | 14.2–14.5 s with TTL 15 s (always ≤ TTL); exchange and refresh refused at once |
| Upstream expiry (8 s Zitadel access token) | session exp = upstream exp (capped), `/switch` and refresh refused right after |
| Zitadel memory idle / after tests | 75–89 MiB / 116–139 MiB; CPU idle < 1 %, 35 % peak sample during logins |
| Postgres (both databases) / mock SSO / exchange service after tests | 83–138 MiB / 118–152 MiB / 31–35 MiB |

## Findings and gaps

1. **Hosted-login branding is per Zitadel organisation, not per tenant.** All personal-account tenants share the
   platform organisation's label policy on Zitadel pages (asserted: alpha and cadence colours never appear there).
   Tenant branding before login therefore lives in our own shell (discovery page), which the spike does. For an
   SSO-only agency Zitadel shows no page at all (one IdP, no password), so its own IdP is the branded page. Pixel
   branding of the credential step for personal-account tenants needs our own login UI on the Zitadel session API
   (or a customised Login V2 deployment fed with tenant branding); not built here.
2. **Zitadel requires an email for every human user** (`invalid AddHumanUserRequest.Email: value is required`).
   Phone-only and child accounts need a synthetic login email; we used the reserved `.invalid` TLD so it can never be
   delivered. Zitadel's own notifications (verification, password reset) would target that address: phone-only
   accounts need SMS for Zitadel's flows (SMS provider, not set up here).
3. **Outgoing calls are SSRF-filtered** (`ZITADEL_HTTPCLIENT_DENYLIST`, all private ranges by default in v4). An agency
   IdP reachable only on a private network needs an explicit, narrow carve-out; the spike carved only its own /24.
4. **Login v1 hides IdP errors**: when the IdP discovery failed, the hosted login showed "internal error (RECOVER)"
   (nil-pointer panic while rendering the error); the v2 `idp_intents` API returned the real cause. Agency SSO
   onboarding needs a probe through that API, not "try a login".
5. **The JWT access token carries the user's organisation** (`urn:zitadel:iam:user:resourceowner:id` with the
   resourceowner scope), so the exchange needs no userinfo call; email is only in userinfo. The exchange checks the
   organisation against the account link and the tenant (`tenant.sso_required`) as a second wall behind Zitadel's
   org-scoped login policy.
6. **Revocation point is the exchange, and refresh is an exchange.** Sessions are stateless and cut within their TTL;
   exchange, refresh and the browser switcher run the same checks in a `tenantTx`, and no session or derived token
   outlives the upstream token. A user deactivated in Zitadel keeps access until the upstream JWT expires (not
   introspected): keep Zitadel access tokens short (minutes) and refresh them, or introspect at exchange time; add a
   session-id deny list pushed over NATS if "cut now" is ever required.
7. **Zitadel does not mark access tokens** (`typ: JWT` on both ID and access tokens, both with `client_id` and the
   same audience). The exchange tells them apart by claims (`jti`, no `at_hash`/`auth_time`/`amr`/`nonce`); revisit
   if Zitadel adopts RFC 9068 `at+jwt`.
8. **`account_links` is the one platform table read across tenants** (to build the switcher before any tenant
   context). Every other read in the identity code goes through `tenantTx` under forced RLS.
9. **Stubbed or not covered**: the browser idle timeout (declared, 30 min) is not exercised by a test; one pre-login
   cookie per browser (two logins started in parallel tabs: the last one wins); messaging authorisation is an interim
   rule until its Cedar policy exists; Login V2 (separate Next.js container behind a proxy) not run; seed through a test admin
   API instead of real commands (ADR 023); profile unlock path (guardian re-auth or staff action) not built; no audit
   records for profile opens or guest mints; guest revocation is TTL only; push tokens and inbox per (account, tenant),
   sign-out per tenant vs global, MFA and passkeys, JIT provisioning (staff are pre-linked to the IdP subject),
   Zitadel backup/restore and upgrade not tested; upstream Zitadel token exposed in the spike's callback page for the
   API tests (a real client keeps it server side or in the app only).

## Verdict on ADR 006

**Confirm** the 26 Nov revision: one platform organisation for personal accounts, agency-owned organisations only
for agencies with their own SSO, Party + Membership in our database, tenant decided by the kernel from discovery and
the account's links, and login identifiers kept out of messaging all worked as designed. Amend it with:

1. Login branding: the shell before login carries tenant branding; Zitadel pages show the platform branding for
   personal-account tenants and the agency's branding (or its own IdP) for agency-owned organisations. Per-tenant
   branding of the credential step needs our own login UI on the session API: decide before UI work, not now.
2. Zitadel needs an email per human user: phone-only and child accounts get a synthetic `.invalid` login email,
   never a ContactPoint; Zitadel notifications for them go by SMS or are off.
3. Session tokens are kernel-signed, stateless, short (target 5 min in production), carry
   `(kind, ten, acc, pty, act_for, rec, org, uexp)`. The exchange is the revocation point and refresh and the browser
   switcher repeat it in full; no session or derived token (profile, guest) outlives its parent or the upstream token;
   profile and guest principals are scoped by the database policy, not only by routes; refusals use reason codes
   (`membership.ended`, `tenant.sso_required`, `identity.upstream_expired`, `profile.locked`, ...).
4. Agency IdP onboarding: SSRF deny list kept, carve-outs per agency only when its IdP is private; onboarding probes the
   IdP through the v2 intent API.
5. Login V2 (or our own UI) before production; v1 is legacy and was used here only to keep the spike to one container.
