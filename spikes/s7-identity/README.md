# Spike S7: identity (ADR 006)

Question: does self-hosted Zitadel, with **personal accounts in one platform organisation** and **agency-owned
organisations only for agencies with their own SSO**, give us multi-agency accounts, federated staff logins, tenant
discovery before login, profile and guest principals and fast revocation, with the tenant decided by the kernel?

Results and verdict: [RESULTS.md](RESULTS.md).

## What runs

| Container | Image | Role |
|---|---|---|
| `ap-s7-pg` | `postgres:17.10-alpine` | Zitadel's database (`zitadel`) and the kernel's (`kernel`, forced RLS) |
| `ap-s7-zitadel` | `ghcr.io/zitadel/zitadel:v4.20.6` (AGPL-3.0) | Identity provider, built-in hosted login (v1) |
| `ap-s7-sso` | `ghcr.io/navikt/mock-oauth2-server:7.0.1` (MIT) | An agency's own SSO (stands in for Entra ID / Google Workspace) |
| `ap-s7-tx` | built from `tx/` (Node 24, TypeScript run directly) | Token-exchange service: the kernel side |
| `ap-s7-runner` | built from `tests/` (`mcr.microsoft.com/playwright:v1.65.1-noble`) | Setup script and headless Playwright tests |

All share the network `ap-s7-net`; the hostnames (`id.s7.test`, `sso.bright.test`, `app.s7.test`, `learn.alpha.test`,
`portal.bright.test`) are network aliases, so browser and back channel use the same issuer URLs. Host ports bind to
`127.0.0.1` only (18080 Zitadel, 18081 SSO, 18090 tx, 18432 Postgres).

Licence note: Zitadel is AGPL-3.0 since v3 (SDKs and API definitions Apache-2.0). Running it unmodified as a separate
service, as here, triggers no source-sharing duty for our code; modifying Zitadel itself would.

## Run

```sh
./run.sh up      # secrets into .local/.env, build, start, wait for Zitadel ready
./run.sh test    # setup (idempotent) + Playwright flows (a)-(g); results in .local/results/
./run.sh down    # containers, volumes, images
```

Heavy steps take the shared lock `~/ap-heavy.lock` (override with `AP_HEAVY_LOCK`). `SESSION_TTL_SECONDS` (default 15
for the spike) sets the app session lifetime.

## Pieces

- `tests/setup.ts`: Zitadel management API (v1 and v2), idempotent. Platform organisation (first instance org),
  project `agency-platform` + PKCE app `kernel-web` (JWT access tokens), label policy per organisation, the
  agency-owned organisation `bright-care` with a generic OIDC IdP (the mock SSO) and a login policy that allows only
  that IdP, test users created through the API (passwords generated into `.local/users.json`), then the kernel seed.
- `tx/src/identity.ts`: the only module that knows Zitadel (PKCE redirect, code redemption, JWKS verification).
- `tx/src/server.ts`: discovery (invitation > custom domain > agency code > remembered choice), exchange, switcher,
  profile session (PIN), guest tokens, refresh, a few kernel API routes, test-only admin routes.
- `tx/src/db.ts`: `tenantTx(ctx)`: the shape the kernel's TenantTx consumes. `SET LOCAL app.tenant_id`,
  `app.account_id`, `app.party_id`, `app.acting_for`, `app.principal_kind` from the verified session token only.
- `tx/src/messaging.ts`: recipient resolution from verified ContactPoints (or a guardian), never identity fields.
- `sql/schema.sql`: kernel tables. `tenants`, `account_links`, `invitations` are platform tables; the rest is tenant
  data behind forced RLS, read through `tenantTx` even by the identity code.

Session token (EdDSA, `typ: ap-session+jwt`, `aud: kernel`):

```json
{ "sid": "…", "kind": "account | profile | guest", "ten": "alpha", "acc": "<zitadel user id> | null",
  "pty": "<actor party> | null", "act_for": "<subject party> | null", "rec": "<guest record>", "iat": 0, "exp": 0 }
```

Why TypeScript and not Rust for the exchange service: the spike's risk is in Zitadel's behaviour (organisations, IdP
federation, branding, tokens), not in the service. Node 24 runs `.ts` directly, so there is no build on the shared
machine, and `jose` gives JWKS + EdDSA in a few lines. The token shape and `tenantTx` settings are what the Rust kernel
will implement (axum + `jsonwebtoken`/`josekit`).
