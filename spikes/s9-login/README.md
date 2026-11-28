# Spike S9: our own login UI on Zitadel's v2 session API, branded per agency

Question: S7 found that Zitadel's hosted login is branded per Zitadel organisation, so agencies sharing the platform
organisation cannot have their own login. Can our own login UI, on Zitadel's v2 session, user, OIDC and IdP intent
APIs, give every agency its own branded login on every step (password, passkey, TOTP, reset, SSO) with the security
walls a login needs, and end in the OIDC flow S7's token exchange accepts?

Results and verdict: [RESULTS.md](RESULTS.md). ADR: [006](../../docs/decisions/006-zitadel-identity.md) (not edited
here; proposed changes are in RESULTS.md).

## What runs

No container image could be pulled on the spike machine (the image registries were blocked or rate-limited), so this
spike runs everything as local processes:

| Process | What | Address |
|---|---|---|
| Postgres 16 (apt, `postgresql-16`) | Zitadel's database. Postgres 17 is not in the distribution's apt sources and the upstream apt repository was blocked | `127.0.0.1:18432` |
| Zitadel **v4.20.6** release binary (AGPL-3.0, checksum-verified by `run.sh`) | Identity provider. The app's Login V2 base URI points at our UI | `localhost:18080` |
| `src/login` | **Our login UI** (TypeScript, Node's `node:http`, no framework) | `login.s9.localhost:18100` |
| `src/rp` | The app: tenant discovery, PKCE, S7's token checks (`src/rp/s7/`, verbatim copies) | `app.s9.localhost:18090`, `learn.alpha.localhost:18090` (alpha's custom domain) |
| `src/sso` | Mock agency SSO, one OpenID realm per agency (stands in for an agency's own provider) | `127.0.0.77:18081` |
| Playwright 1.63 (preinstalled), headless Chromium | Flow, security and mutation tests | |

Chromium resolves `*.localhost` to the loopback address, so the browser sees distinct hosts without DNS. Zitadel's
SSRF deny list is kept, with only `127.0.0.77/32` carved out for the mock SSO (`run.sh`).

## Run

```sh
./run.sh up       # secrets into .local/.env, Zitadel binary, Postgres cluster, Zitadel first init
./run.sh test     # setup (users recreated) + services + flows, security and fitness tests
./run.sh mutate   # setup + mutation check (each protection removed in a copy; its test must fail)
# The code-level protections are also in the repository's tests/mutations.d/spike-s9-login.yaml (ids s9-*, ci: false); with the
# stack up and set up: S9_LOCAL=<this directory>/.local scripts/mutate.sh --only s9-csrf-token,...
# (each entry runs ./run.sh check <pattern> <test files> in a scratch copy against the running Zitadel).
./run.sh stop     # stop everything; ./run.sh down also deletes the database and bootstrap files
```

Heavy steps take the shared lock `~/ap-heavy.lock` (override with `AP_HEAVY_LOCK`), as in S7.

## How a login runs

1. The app discovers the tenant (invitation > custom domain > agency code > remembered choice, S7's order) and sends
   the browser to Zitadel's `/oauth/v2/authorize` with PKCE. The tenant travels in the **redirect URI**
   (`/t/<tenant>/callback`, or the tenant's custom domain as host), which Zitadel validates against the app's
   registered URIs. Unknown scopes are dropped by Zitadel, so a scope cannot carry it.
2. Zitadel redirects to our UI: `/login?authRequest=V2_…`. The UI reads the auth request with the login client's PAT
   (`IAM_LOGIN_CLIENT`, created by Zitadel's first-instance setup), opens a **flow** bound to the browser by an
   HttpOnly `__Host-` cookie nonce, and redirects to `/f/<flow>` (no auth request id in later URLs).
3. Steps call Zitadel: `POST /v2/sessions` (user + password, or user + WebAuthn challenge), `PATCH /v2/sessions/{id}`
   (TOTP, WebAuthn assertion), `POST /v2/users/{id}/password_reset` with `returnCode` (the UI sends the code itself,
   branded, to a capture outbox), `POST /v2/users/{id}/password` with the code, `/totp`, `/passkeys`,
   `POST /v2/idp_intents` and `POST /v2/idp_intents/{id}` for the agency SSO.
4. `POST /v2/oidc/auth_requests/{id}` with the Zitadel session returns the app's callback URL with a code; the app
   redeems it (PKCE), verifies the access token with S7's `verifyAccessToken`, and issues S7's session token into an
   HttpOnly cookie.

## Pieces

- `config/tenants.json`, `config/keys.json`, `config/i18n/{en,fr}.json`, `config/logos/`: tenant branding, discovery
  keys, SSO, declared config keys (rate limits, floors, lockout, reset code expiry) and translated reason codes.
- `src/login/server.ts`: flows, steps and walls (flow lock, allowed steps, finish gate, rate limits, timing);
  `src/login/policy.ts`: which factors a sign-in needs and whether Zitadel's session has them (pure, unit-tested);
  `src/login/views.ts`: pages; `static/login.js`: the only script (WebAuthn: passkey sign-in, second step,
  registration); `static/login.css`: layout, colours only from `/brand/<tenant>.css`.
- `src/shared/zitadel.ts`: the only module that calls Zitadel from the UI.
- `tests/setup.ts`: Zitadel setup through its APIs (orgs, project, app with our login, lockout policy, reset code
  expiry, IdPs, users recreated every run). `tests/flows.test.ts`, `tests/security.test.ts`,
  `tests/fitness.test.ts`, `tests/policy.test.ts`, `tests/timing.ts` (timing comparison with a threshold from the
  measured spread), `tests/mutate.ts` (`./run.sh mutate [id,id|from:id]`).
