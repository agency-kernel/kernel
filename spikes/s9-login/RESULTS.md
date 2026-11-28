# S9 results: own login UI on Zitadel's v2 session API

Status: **passed, 76 of 76 tests** (26 Nov 2026, after review round 2, from a clean setup, `./run.sh test`), and
the flow and security files pass again on the same stack without setup (hermetic). **Mutation check:** the 40
code-level S9 entries of the repository's `tests/mutations.d/spike-s9-login.yaml` (`s9-*`) are all caught by `scripts/mutate.sh`
with their `fails_with` assertion; Zitadel's lockout policy and 5 hygiene checks are killed by the spike runner.
Details and the last full spike-runner table below.
Decision record: [ADR 006](../../docs/decisions/006-zitadel-identity.md), not edited here. Verdict at the end:
**build our own login UI**, with the ADR changes proposed below.

## Setup

- **How Zitadel ran:** Docker was installed but no image could be pulled (one registry's blob host is not allowed by the
  machine's network policy, the other answered 429). Following the fallback, `run.sh` downloads
  Zitadel's **v4.20.6** release binary, checks its SHA-256 against the release's `checksums.txt`, and runs it with
  `start-from-init` against a local Postgres cluster. **Postgres is 16.15 from apt, not 17**: the distribution's apt
  sources carry only 16, and the upstream Postgres apt repository was blocked. Zitadel v4 supports Postgres 14+;
  nothing in this spike depends on the Postgres version, but S7 ran on 17.10.
- Zitadel's first-instance setup creates the platform organisation, an admin machine user (setup script) and a
  **login client** machine user with a PAT and role `IAM_LOGIN_CLIENT`. The login UI uses only that PAT; it was
  enough for every call (sessions, users, reset codes, TOTP, passkeys, unlock, IdP intents, auth requests).
- Organisations: `platform` (personal accounts of both agencies), `alpha-staff` and `cadence-staff` (agency-owned,
  each with a generic OIDC IdP to the mock SSO and a login policy that allows only that IdP). Lockout policy of the
  platform organisation from our config: 3 password attempts, 5 OTP attempts. Reset code: 8 characters, 900 s.
- Tenants (config): **alpha** (English, custom domain `learn.alpha.localhost`, agency code `ALPHA`, green) and
  **cadence** (French, agency code only, orange). Both share the platform organisation.
- 29 test accounts, deleted and recreated by every setup run (25 s, almost all of it password hashing).
- Machine: 4 vCPU, 15 GiB; Node 22.23 (type stripping), Chromium 158 headless from Playwright 1.63.

## Flows (both agencies)

| Flow | What was checked | alpha | cadence |
|---|---|---|---|
| Discovery and branding | Invitation link, custom domain (alpha), agency code, remembered choice: the app's shell and then **our login page** show the agency; the neutral start shows platform branding and an agency-code form that restarts the login for the agency | pass | pass |
| User name or email + password | Both identifier kinds; enrolment offer (skipped); app session from S7's `verifyAccessToken` and `session.issue`, tenant, account and organisation asserted | pass | pass |
| TOTP second factor | Asked after the password because the account has TOTP; wrong code → `mfa.code_invalid` on a branded page; right code → app | pass | pass |
| TOTP enrolment | From the enrolment offer; the otpauth URI's issuer is the **agency's name** (Zitadel's says `ZITADEL`); next login asks for the code | pass | pass |
| Passkey | Registration after the password, then login with the passkey alone, with Chromium's virtual authenticator (CTAP2, resident keys, user verification) | pass | pass |
| Reset by captured email code | Code fetched from Zitadel (`returnCode`), sent by us to the capture outbox in the agency's name and colours; new password set with the code; sign-in with it | pass | pass |
| Reset by captured SMS code | Phone-only account (synthetic `.invalid` login email): the code goes by SMS, nothing to the synthetic address | pass | pass |
| Agency SSO | Button labelled per agency and language → `POST /v2/idp_intents` → the agency's IdP → back → intent read, linked account checked to be in the agency's own organisation → session with the intent check → app session with that organisation | pass | pass |
| Branding on every step | 43 page checks across the flows (identifier, password, enrolment, TOTP, passkey, reset start, reset code, reset done, refusals): logo loaded, name, primary and background colours equal the tenant's config; alpha and cadence never share a value | pass | |
| No tokens in URLs or pages | 615 request URLs and 152 HTML/JSON documents of all flows scanned: no JWT/JWE-shaped value, no `access_token`, `id_token`, `sessionToken`; exceptions by protocol only (below) | pass | |

## Security tests and mutation check

Each protection has a test that **passes on the code** and **fails with the protection removed**. `tests/mutate.ts`
copies the sources, removes one protection (exact snippet, found exactly once), restarts the services from the copy,
runs that protection's tests, then restores the services. Baseline and mutant are run back to back.

**Repository registry (hand-off run):** the 32 code-level protection mutants (the two two-place mutants above split
into one entry per place) are also in the repository's `tests/mutations.d/spike-s9-login.yaml` (`s9-*`, `ci: false`) and were run by
`scripts/mutate.sh` against the final code: **32 of 32 caught** with their `fails_with` assertion. Zitadel's lockout
policy (configuration, not code) and the 5 hygiene mutants were run by the spike runner at the same commit: all
killed. The table below is the last full run of the spike runner (36 mutations), before two tests were made
hermetic (lesson S47).

A mutant counts as killed only if its test passed on the unmutated code, failed on the mutant, the failing output matches `fails_with` (the assertion that guards that wall, as in the repository’s mutation registry (`tests/mutations.d/spike-s9-login.yaml`)), and the output has no load or connection error.

**Protections (31 of 31 killed)**

| Mutation | Protection removed | Test that must fail (first failure) | `fails_with` (the wall’s own assertion) | Baseline: passed | Mutant: failed |
|---|---|---|---|---|---|
| `csrf-token` | CSRF token on every form | [alpha] CSRF: a form without its token is refused, nothing is checked | `form without its CSRF token refused` matched | 2 | **2 of 2** |
| `csrf-origin` | Origin check on every post | [alpha] CSRF: a post from another origin is refused even with the token | `post from another origin refused` matched | 2 | **2 of 2** |
| `flow-binding` | Login state bound to the browser (pre-login cookie nonce) | [alpha] login state from another browser is refused | `another browser cannot (open\|post to) the flow` matched | 2 | **2 of 2** |
| `flow-lock` | One request at a time per flow | [alpha] one request at a time per flow | `second request while one is in flight refused` matched | 2 | **2 of 2** |
| `step-guard` | Each action only from its own steps | [alpha] each action only from its own steps (no identity swap after the first factor) | `login\.step_invalid` matched | 2 | **2 of 2** |
| `finish-gate` | Finish gate: Zitadel's session must carry the required second factor | finish gate: right user and every required factor, else refused | `second factor missing` matched | 1 | **1 of 1** |
| `finish-gate-user` | Finish gate: Zitadel's session must be the flow's user | finish gate: right user and every required factor, else refused | `another user` matched | 1 | **1 of 1** |
| `mfa-all-factors` | Every enrolled second factor (U2F, OTP, passkey) requires a second step, not only TOTP | [alpha] passkey registration and login (virtual authenticator) | `passkey second step offered\|error: \\|-\s+(U2F\|PASSKEY)\s` matched | 3 | **3 of 3** |
| `mfa-unknown-method` | Unknown authentication method types fail closed | policy: unknown method types fail closed | `unknown method types must fail closed` matched | 1 | **1 of 1** |
| `mfa-force` | forceMfa from the login policy | policy: forceMfa from the login policy | `forceMfa forces a second factor` matched | 1 | **1 of 1** |
| `mfa-forced-enrolment` | A required enrolment cannot be skipped | forceMfa in the organisation's login policy: enrolment cannot be skipped and the new factor is proved (both agencies) | `enrolment required\|login\.step_invalid` matched | 1 | **1 of 1** |
| `rate-ip` | Rate limit per client IP | [alpha] rate limit per client IP, before any account | `per-IP limit refuses the 4th attempt` matched | 2 | **2 of 2** |
| `rate-account-name` | Rate limit per account: normalised name (unknown names counted too) | [alpha] rate limit per account, from config | `per-account limit for an unknown name` matched | 2 | **2 of 2** |
| `rate-account-uid` | Rate limit per account: resolved account (user name and email share a budget) | [alpha] rate limit per account: user name and email of one account share one budget | `one budget per account across its names` matched | 2 | **2 of 2** |
| `rate-tenant-soft` | Tenant limit slows down instead of refusing everyone | [alpha] tenant limit slows attempts down instead of refusing the agency | `nobody is refused because of the tenant limit` matched | 2 | **2 of 2** |
| `rate-tenant-off` | Tenant limit applies at all | [alpha] tenant limit slows attempts down instead of refusing the agency | `4th attempt slowed` matched | 2 | **2 of 2** |
| `enum-same-answer` | Same answer for unknown accounts | no user enumeration: same page for unknown, wrong password and locked accounts (both agencies) | `unknown (name\|email) answers like a wrong password` matched | 1 | **1 of 1** |
| `enum-password-timing` | Unknown and locked accounts take the time of a real password check | no user enumeration: similar timing on every step (password, reset request, reset finish, passkey options) | `unknown \d+ ms vs wrong \d+ ms` matched | 1 | **1 of 1** |
| `enum-reset-floor` | Response floor on reset requests | no user enumeration: similar timing on every step (password, reset request, reset finish, passkey options) | `(reset\|passkey options) known \d+ ms vs unknown \d+ ms` matched | 1 | **1 of 1** |
| `enum-reset-finish-timing` | Reset finish for unknown accounts takes the time of a real code check | no user enumeration: similar timing on every step (password, reset request, reset finish, passkey options) | `reset finish known \d+ ms vs unknown \d+ ms` matched | 1 | **1 of 1** |
| `enum-reset-expiry` | Unknown accounts get "expired" at the same moment as known ones | [alpha] expired reset code is refused with its own reason | `expired code refused \(unknown account\)` matched | 2 | **2 of 2** |
| `enum-reset-password-rules` | Password rules checked before anything account-dependent | [alpha] a weak new password gets the same answer whether the account exists or not | `reset\.password_rejected` matched | 2 | **2 of 2** |
| `enum-passkey-options` | Passkey options without credential ids | no user enumeration: passkey options look the same for unknown accounts and accounts with passkeys | `allowCredentials` matched | 1 | **1 of 1** |
| `org-scope` | Password accounts looked up in the platform organisation only | [alpha] password accounts are looked up in the platform organisation only | `account outside the platform organisation is not found` matched | 2 | **2 of 2** |
| `sso-org-wall` | SSO account must live in the agency's own organisation | SSO organisation wall: a tenant configured with an IdP whose account lives outside the agency organisation gets no staff sign-in | `staff sign-in refused by the organisation wall` matched | 3 | **1 of 3** |
| `lockout-policy` | Zitadel's lockout policy (set from config by setup) | [alpha] lockout from Zitadel's policy, same answer as a wrong password, lifted by a reset code | `right password refused once locked` matched | 2 | **2 of 2** |
| `sso-binding` | SSO return bound to the started intent | [alpha] SSO return is bound to the intent this flow started | `forged intent refused` matched | 2 | **2 of 2** |
| `csp-framing` | frame-ancestors 'none' (and X-Frame-Options) | CSP: no inline script, frame-ancestors none, and the login cannot be framed | `frame-ancestors 'none'` matched | 1 | **1 of 1** |
| `csp-inline` | CSP script-src 'self' (no inline script) | CSP: no inline script, frame-ancestors none, and the login cannot be framed | `script-src 'self' only` matched | 1 | **1 of 1** |
| `token-in-page` | No upstream token in the app page (S7 spike shortcut put it there) | no tokens in URLs or page source (all flows above) | `token-like value in the page` matched | 3 | **1 of 3** |
| `token-in-url` | No Zitadel session token in a URL | no tokens in URLs or page source (all flows above) | `token-like value in URL` matched | 3 | **1 of 3** |

**UX and hygiene checks (5 of 5 killed; not counted as protections)**

| Mutation | Protection removed | Test that must fail (first failure) | `fails_with` (the wall’s own assertion) | Baseline: passed | Mutant: failed |
|---|---|---|---|---|---|
| `reset-expired` | Expired reset code has its own reason | [alpha] expired reset code is refused with its own reason | `expired code refused \(known account\)` matched | 2 | **2 of 2** |
| `sso-cause` | SSO error shows the provider's cause | [alpha] SSO error shows the provider's real cause | `the cause is shown` matched | 2 | **2 of 2** |
| `i18n-missing` | Every reason code translated | reason codes: declared, used, and translated in every locale | `no text for login\.rate_limited` matched | 1 | **1 of 1** |
| `config-literal` | Limits from declared config, not literals | config keys: every declared key is read, every read key is declared | `declared keys = read keys` matched | 1 | **1 of 1** |
| `tenant-in-code` | No tenant names in code | no tenant ids, names, agency codes, realms or colours in code: they come from tenant config | `names \"cadence\"\|names "cadence"` matched | 1 | **1 of 1** |

Run: one uninterrupted `./run.sh mutate` after the final `./run.sh test` (67 of 67), 36 mutations, about 9 min of test time plus a service restart per mutation. Rows where the mutant fails 1 of 3: the flows token scan runs after two flow tests that still pass.

What each security test does (all at both agencies unless noted):

- **CSRF:** a password form with its CSRF field removed → 403 `request.csrf_invalid`, branded page, no password
  check made. A post with the right token and cookie but another Origin → 403 `request.origin_invalid`.
- **State from another browser:** browser B opens A's flow URL → 400 `login.state_mismatch`, B's page has neither
  A's tenant nor a CSRF token; B posts A's form with A's CSRF token and the right password → 400; A then completes.
- **Flow integrity (review round 1):** a second request while one is in flight on the same flow → 409 `login.busy`;
  each action is accepted only from its own steps (after the password of an account with TOTP, posting another name
  or password, skipping, or starting a reset → 409 `login.step_invalid`; no second step, enrolment or passkey finish
  before an account is known). Before finishing, the login reads Zitadel's session and requires the flow's user and
  every required factor (`login.incomplete` otherwise; unit-tested in `tests/policy.test.ts`).
- **Second factors from policy (review round 1):** an account with a passkey that signs in with its password must
  pass a WebAuthn second step (flow test); with `forceMfa` on the organisation's login policy, a password-only
  account must enrol (no skip; a posted skip → 409) and then prove the new factor in the same sign-in. U2F, OTP SMS,
  OTP email and unknown method types are routed or refused in the unit tests.
- **Rate limits:** per client IP first (limit lowered to 3 through the test API: 4th → 429 whatever the names; a
  second client address keeps its own budget; behind a declared trusted proxy the forwarded address is the key, and
  a forwarded header from any other peer is ignored);
  per account on the resolved account and the normalised name (6 attempts → 401, 7th → 429 `login.rate_limited`
  for an unknown name; the user name, its spacing and case variants and the account's email share one budget;
  another name still 401). The tenant-wide limit (lowered to 3 for every tenant) **slows** the 4th attempt (2.4 s instead of 0.9 s)
  and refuses nobody; the other agency is not slowed. All limits are declared config keys with min and max; a tenant value can only lower the platform's.
- **Lockout (Zitadel policy):** 3 wrong passwords, then the right one → 401 `login.failed`, page identical to an
  unknown account's; a reset code lifts the lock (`/v2/users/{id}/unlock`) and the new password signs in.
- **No user enumeration:** same status and page (after replacing the typed name) for an existing account with a
  wrong password, an unknown name and an unknown email; reset request answers identically; a weak new password →
  `reset.password_rejected` for both. **Timing on every step** (alpha, medians, final run): password **unknown 922 ms, wrong
  password 884 ms, locked 907 ms**; reset request known 252 ms, unknown 251 ms; reset finish (wrong code, 12
  interleaved samples) known 15.5 ms, unknown 13.5 ms; passkey options known 151.0 ms, unknown 151.3 ms. Thresholds
  are set from the leak measured without each protection (mutation run: password 904 ms, reset request ~18 ms, reset
  finish 17 ms, passkey options 13 ms): 20 % of a password check, 5 ms, 8 ms and 5 ms. Later, the fixed 8 ms on reset
  finish flaked once on unmutated code (17 vs 25 ms); it now uses 40 interleaved pairs after a warm-up and a threshold
  from the run's spread (3 standard errors, at least 5 ms, at most 10 ms or the test fails as too noisy;
  `tests/timing.ts`, S71). Passkey options have the same shape (keys, rpId, challenge length, no `allowCredentials`) for an
  account with a passkey, one without, and an unknown name.
- **Expired reset code:** code expiry lowered to 2 s through Zitadel's admin API (and the login's copy of the key);
  a wrong code first → `reset.code_invalid`; after 3 s the right code → 410 `reset.code_expired`; an unknown account
  gets the same two answers at the same moments; expiry restored. A fitness check keeps the flow lifetime (600 s)
  below the code lifetime (900 s), so in production config "expired" cannot appear within a flow at all.
- **Organisation walls:** a password account living in the agency-owned organisation is not found by password
  sign-in (`login.failed` with the right password). Zitadel refuses to link a platform account to an agency's
  organisation IdP; with the tenant misconfigured to an instance-level IdP (where such a link exists), the login's
  own wall refuses the staff sign-in (403 `sso.not_linked`).
- **SSO error with its real cause:** "Deny" at the agency IdP → 502 `sso.failed` with the provider's own cause
  shown: *access_denied: user_not_assigned: the signed-in user is not assigned to a role for this application*.
  A forged intent id on our return URL → 400 `login.state_mismatch`.
- **CSP:** `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self';
  form-action 'self' <app origin> <agency IdP origin>; base-uri 'none'; frame-ancestors 'none'` (plus
  `X-Frame-Options: DENY`, `Referrer-Policy: same-origin`); a page that frames the login gets nothing.
- **Reason codes:** 24 codes, each with English and French text (fitness test); cadence's refusal page is French.

Fitness tests (no services): S7 code copied verbatim (`src/rp/s7/` equals S7's files); every declared config key is
read and every read key declared; every reason code declared, returned somewhere and translated; same keys in every
locale; no tenant id, name, agency code, realm or colour in any source file.

## Review round 1 (independent review of a199fa5: changes needed)

| Finding | Fix (generic) | Tests | Mutations (all killed) | Lesson |
|---|---|---|---|---|
| High: a race on one flow. No step guard on identifier and password, shared fields written after awaits: another account's password-only session could finish a sign-in and skip its second factor; the passkey path could finish with a user check only | One request at a time per flow; an allowed-steps table for every action; each action commits once after its awaits; a finish gate reads Zitadel's session and requires the flow's user and every required factor, failing closed | `one request at a time per flow`, `each action only from its own steps…` (both agencies), `finish gate…` (unit) | `flow-lock`, `step-guard`, `finish-gate`, `finish-gate-user` | S38 |
| Medium: only TOTP counted as a second factor; forceMfa never read; a passkey added from the enrolment offer left password-only sign-in working | `policy.ts`: required factors from the account's methods and the organisation's login policy; second step by TOTP or WebAuthn (passkey, U2F); unsupported or unknown methods refuse; a forced enrolment has no skip and the new factor is proved | `policy: …` (4 unit tests), passkey flow (password + passkey second step), `forceMfa in the organisation's login policy…` (both agencies) | `mfa-all-factors`, `mfa-unknown-method`, `mfa-force`, `mfa-forced-enrolment` | S39, -16 |
| Medium: enumeration on reset finish (fixed 50 ms for unknown accounts; reasons only known accounts could get) | Password rules checked first; unknown accounts wait like a real code check and get "expired" at the same moment; fitness: flow lifetime below code lifetime; timing test on every step | `similar timing on every step…`, `a weak new password…`, `expired reset code…` (unknown account included), fitness | `enum-reset-finish-timing`, `enum-reset-expiry`, `enum-reset-password-rules` | S41 |
| Low: the account limit was keyed on tenant + raw text; the tenant limit could lock a whole agency out | Per-IP limit first; account limit on the resolved account and the normalised name, no tenant in the key; the tenant limit slows down and refuses nobody | `rate limit per client IP…`, `…share one budget`, `tenant limit slows attempts down…` (both agencies) | `rate-ip`, `rate-account-name`, `rate-account-uid`, `rate-tenant-soft`, `rate-tenant-off` | S33 |
| Mutations overstated; sso-cause relied on a timeout; walls without mutations | Mutants labelled protection / hygiene and counted apart; explicit presence assertion; new tests and mutations for the step guards, MFA routing, the SSO organisation wall (made reachable through an instance-level IdP misconfiguration) and the platform-organisation look-up scope | `SSO organisation wall…`, `password accounts are looked up in the platform organisation only`, `Zitadel refuses an IdP link…` | `sso-org-wall`, `org-scope` | S42, -19, -21 |

Found during the round: Zitadel offers passkeys only for a WebAuthn challenge requiring user verification and U2F
keys only for one that does not (S40); Zitadel panics at start on a host without a private IP unless the
machine id comes from the hostname (S44); the first look-up-scope test was stopped by Zitadel's own
per-organisation login policy, not by our wall (S45); and a timing threshold of 15 ms would have let a 13 ms
reset-finish leak pass (tightened to 5 ms before the run, S36).

## Review round 2 (review of 67de976: changes needed)

| Finding | Fix (generic) | Tests | Mutations (registry) | Lesson |
|---|---|---|---|---|
| F1: the tenant-limit test passed with all agencies in one bucket (only the tenant under test had a low limit) | Every tenant gets the same lowered limit in the test, so a shared bucket would slow the other agency | `tenant limit slows attempts down…` (both agencies) | `s9-rate-tenant-key` | S49 |
| F2: a tenant value raised the platform's limit (cadence 400 > 300); no bounds, no clamping | Every numeric key declares min and max; values are clamped; a tenant value only lowers the platform's (cadence now 250); fitness check on bounds and tenant values | `config: …` (2 unit tests), fitness `config bounds…` | `s9-config-tenant-lowers`, `s9-config-bounds`, `s9-config-tenant-above-platform` | S50 |
| F3: no test of two clients' per-IP budgets; client address not declared | Client address = socket peer, or the nearest untrusted forwarded hop when the peer is a declared trusted proxy (`login.client_ip.trusted_proxies`); tested from distinct loopback source addresses | `per-IP budgets are per client address, and only a trusted proxy's forwarded address counts` (both agencies) | `s9-rate-ip-key`, `s9-ip-trusted-proxy` | S51 |
| F4: removing the finish gate's call broke no test; flow tests not hermetic | Test API finishes a flow whose session lacks the required TOTP → `login.incomplete`; TOTP, enrolment, reset and lockout tests use fresh accounts | `finish gate: a session missing a required factor…` (both agencies); flow and security files rerun on the same stack without setup | `s9-finish-gate-call` | S52, -30 |
| F5: the spike mutation runner always exited 0 | Non-zero on a survivor, a short run, an unknown id or `from:`, an empty selection | `tests/mutate-cli.test.ts` | `s9-mutate-exit` | S53 |

## Numbers

Browser steps (Playwright, headless Chromium; n = samples across both agencies):

| Step | p50 | p95 |
|---|---|---|
| Identifier → password page (no Zitadel call) | 60 ms | 66 ms |
| Password → next page (one Zitadel password check) | 981 ms | 1001 ms |
| Password login end to end: app "Sign in" → app session (two redirects through Zitadel, enrolment skip, code redemption, S7 checks) | 1406 ms | 1423 ms |
| TOTP code → app session | 101 ms | |
| Passkey registration → app session | 54 ms | |
| Passkey login (after the identifier) → app session | 56 ms | |
| Reset: send code (response floor 250 ms) | 330 ms | 367 ms |
| Reset: set the new password (one hash) | 976 ms | 984 ms |
| SSO end to end: button → agency IdP → app session (IdP form filled at once) | 362 ms | |

Zitadel calls made by the login UI (server side, all tests): auth request read 7 ms p50; user search 7 ms;
**`POST /v2/sessions` with a password 900 ms p50 / 930 ms p95** (Zitadel's default bcrypt cost: this is the cost
of every password login and the reason the enumeration defence has to wait); `PATCH /v2/sessions` (TOTP, WebAuthn)
9 ms; finish auth request 11 ms; reset code 7 ms; set password with code 895 ms; TOTP and passkey registration
9–11 ms; IdP intent start 14 ms, read 11 ms.

Size of what the browser loads (raw / gzip): **login.js 2,780 / 1,200 B** (loaded only on WebAuthn pages),
login.css 1,337 / 648 B, tenant stylesheet 49 B, logo 295–301 / 227–231 B. Pages are server-rendered HTML of
2–4 kB. The login UI is about 870 lines (TypeScript, its script and shared modules), the app and the mock SSO another 210; one runtime dependency
(`jose`, for the app and the mock SSO; the login UI itself has none).

Zitadel start: first init 4.4 s, restart 0.7 s (binary, no container).

## Findings

1. **Our own login brands every step per agency, including the reset message and the TOTP issuer.** Two agencies
   in the same Zitadel organisation get different logos, colours, names and languages on every page. Zitadel's own
   notifications would still carry the organisation's branding, so the UI fetches reset codes (`returnCode`) and
   sends them through our messaging, branded per tenant (lesson S32).
2. **The tenant cannot travel in a scope**: Zitadel drops unknown scopes from the auth request. It travels in the
   redirect URI (`/t/<tenant>/callback` or the custom domain), which Zitadel validates against the app's registered
   URIs, so onboarding a tenant registers its redirect URIs (S27). Agency codes typed on the neutral login restart
   the login at the app with the tenant's redirect URI, so app and login always agree on the tenant.
3. **Zitadel's session API enumerates accounts by itself**: unknown account 40 ms "User could not be found",
   locked 11 ms "Errors.User.NotActive", wrong password ~900 ms "Password is invalid" with `failedAttempts`. Email
   is not resolved by the session API (the UI searches users by email). The UI hides all of it (S25).
4. **A decoy account does not hide timing**: checking unknown names against a decoy Zitadel account first made the
   medians equal, but after about 50 failed checks that account's check took **9.9 s** while a fresh account in the
   same organisation took 0.9 s. We did not identify Zitadel's mechanism. Unknown and locked attempts now wait for a
   duration drawn from recent real checks, and nothing is written to Zitadel. Open question for production: real
   accounts under a sustained guessing attack may slow down the same way (the rate limits bound it).
5. **Passkeys:** Zitadel lists the account's credential ids in the login challenge and does not ask for a
   discoverable credential at registration. The UI requires a resident key and drops the ids, so the options look
   the same for every name (S26). The WebAuthn relying party is the login host; one login host for all agencies
   keeps passkeys usable across them, per-agency login domains would split them.
6. **IdP intents:** the success redirect carries the intent token in the URL (Zitadel's design); the failure redirect
   carries the provider's `error` and `error_description` and no token, so the cause is read from there, not from
   the intent API (S7 finding 4 read it through the API for a discovery failure). The UI binds both to the flow and
   to the intent it started (S31).
7. **Lockout:** Zitadel's lockout is per organisation; a locked user answers fast with a generic error. Unlock
   needs an explicit `/unlock` after a successful reset. Once a reset code has expired Zitadel answers "Code is
   expired" for any value.
8. **Browser quirks that broke our own walls:** `Referrer-Policy: no-referrer` makes Chromium send `Origin: null`
   on same-origin form posts (S29), and CSP `form-action` is checked on every redirect after a post (S30).
9. **Tooling:** Zitadel started inside the shared `flock` inherited the lock and blocked every later heavy job on
   the runner (S35); `run.sh up` now fails if the lock is still held.
10. **Zitadel is eventually consistent for unlocks and policy changes**: a sign-in right after a reset sometimes still
    saw the account locked, and a test right after a lockout-policy change sometimes still saw the old policy. The UI
    now waits (bounded, 3 s) for the account to be reported active after an unlock (S37).
11. **The mutation check found three weak tests** on its first run (S36): a timing tolerance of 60 ms against a
    15–18 ms leak (reset floor), a passkey test relying on an earlier test's passkey, and a token scan that exempted
    whole callback URLs instead of the `code` parameter (a session token appended to the callback URL passed). A
    fourth (lockout) was unstable because of finding 10. All four were fixed before the final run.
12. **Two flaky tests found in review** (S71, S72): the reset-finish timing threshold was fixed inside
    the run's noise (now derived from the measured spread, failing closed when too noisy), and TOTP codes were read
    at any point of their step (now always from a fresh, unused step; a failed step assertion shows the page's reason
    code).

Not covered or stubbed: limiter and flows in memory (one process; production needs a shared store); the per-account
limit still lets anyone block a known account's sign-in for a window (the IP limit only bounds each client); no
self-registration, no SMS or U2F second factor, no "remember this device", no JIT provisioning of SSO staff (they
are pre-linked); passkey enrolment only after a password in the same flow; reset messages go to a capture file, not
a real adapter; the mock SSO stands in for an agency IdP; no TLS (Chromium treats `*.localhost` as secure);
logout and session management on Zitadel's side not built; accessibility not reviewed; Postgres 16 instead of 17.

## Proposed changes to ADR 006

1. Replace amendment 1 ("decide before UI work") and amendment 5 ("Login V2 or our own login UI") with: **our own
   login UI on Zitadel's v2 session, user, OIDC and IdP intent APIs**, registered as the app's Login V2 base URI and
   running with a login-client service account (`IAM_LOGIN_CLIENT`) only. It brands every step per tenant from
   tenant config; Zitadel's hosted login is not used.
2. **Tenant to login:** the discovered tenant travels in the registered redirect URI (`/t/<tenant>/callback` or the
   tenant's custom domain); tenant onboarding registers these URIs. The login UI never trusts anything else for
   branding.
3. **Recovery messages are ours:** reset codes are fetched from Zitadel and sent by our messaging in the tenant's
   branding, to the account's verified email, or by SMS when the login email is synthetic.
4. **Login walls are part of the decision**, with the checks in `docs/lessons.d/s9-login.md`: browser-bound flow
   and CSRF on every step; one request at a time per flow, actions only from their steps, and a finish gate that
   reads Zitadel's session (flow's user, every required factor); required factors from the account's methods and
   the organisation's login policy (`forceMfa`), failing closed; rate limits per IP and per account from config,
   the tenant-wide limit slowing down rather than refusing; Zitadel's lockout from config with unlock by recovery;
   no user enumeration on any step (same answers and timing; passkey options without credential ids); no tokens in
   URLs or pages; strict CSP with `frame-ancestors 'none'`; reason codes with translated text.
5. **One login host** for all tenants (WebAuthn relying party = login host), so a person's passkey works for all
   their agencies; custom domains brand the app, not the login host.
6. Agency SSO onboarding (amendment 4) uses the same intent flow the login uses; a provider's error is shown with
   its cause.
7. Open, for the kernel build: shared stores for flows and limits (the per-flow lock then needs the store's
   compare-and-set), the client IP behind the edge proxy (trusted header), U2F and OTP SMS/email second steps
   (routed and refused today), and the check-latency behaviour of accounts with many failed checks (finding 4).
