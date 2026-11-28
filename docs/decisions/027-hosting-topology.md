# 027. Hosting topology: packed containers on a managed PaaS, Cloudflare at the edge

- **Status:** accepted (proposal for spending: nothing paid is created without the owner's yes; prices to confirm)
- **Date:** 2026-11-27

## Context

The platform is one Rust binary, a multi-tenant shared schema on Postgres 17 with forced RLS, and Zitadel for
identity. Buyers are EU service agencies; personal data of minors may be stored, so GDPR and EU residency matter in
every sale. The team is small: no VMs to patch, no self-managed database. Three independent reviews (security and
tenancy, reliability and operations, cost and vendor) approved this topology with fixes; the fixes are part of the
decision below.

## Decision

1. **Packed, not VMs, not microservices.** One OCI image runs three roles chosen by a flag: `api`, `worker`,
   `migrate`. Each role is its own component on DigitalOcean App Platform (EU region, private network):
   - `api`: 2–3 instances, `/livez` and `/readyz` (shared database reachable, packs loaded, every migration of the
     build recorded with its checksum; a dedicated database that is not ready is listed as `degraded` and does not
     make the instance unready), rolling deploys; it never runs migrations;
   - `worker`: 1 instance, jobs claimed with `FOR UPDATE SKIP LOCKED` and a lease, graceful stop on SIGTERM;
   - `migrate`: a pre-deploy job, the only holder of the owner role (`MIGRATE_DATABASE_URL`); it records each
     migration and its checksum in `kernel_migrations` and refuses an edited or unknown one, or a pending one that
     sorts before the newest applied one; the deploy fails if it
     fails.
   - The role is required (`--role` or `AP_ROLE`): a component without one does not start.
2. **Edge: Cloudflare free plan.** DNS, TLS, WAF, CDN, DDoS. The app rejects requests without the origin secret
   header set by Cloudflare, so the platform's `*.ondigitalocean.app` address cannot bypass the edge. Admin consoles
   sit behind Cloudflare Access with MFA.
3. **Data: DigitalOcean Managed Postgres 17** with a standby node in prod, PITR, PgBouncer in transaction mode.
   Trusted sources only, `sslmode=verify-full`. Per database: an owner role and a restricted app role (no
   `BYPASSRLS`, not superuser, not owner). The tenant context is set per transaction (`SET LOCAL`).
4. **Identity: Zitadel, in two stages.**
   - **MVP:** Zitadel Cloud free tier, EU region. Nothing to host; the same OIDC integration.
   - **Prod:** self-hosted Zitadel, 2 instances of 1 GB, its database on the app cluster as a separate database
     with its own roles, a connection cap and a `statement_timeout`. It moves to its own cluster at about 500
     tenants or when a contract asks for isolated identity data.
5. **Files and backups: Cloudflare R2, EU jurisdiction.** Private bucket, presigned URLs issued after a tenant
   check, object keys prefixed by tenant id. A nightly encrypted `pg_dump` goes to R2 with object lock.
6. **Operations.** Grafana Cloud free (EU stack) and external uptime checks; logs keep only a field allowlist
   (tenant id, user id), retention ≤ 30 days. Recovery targets: RPO 5 min, RTO 2 h; a monthly PITR drill and a
   quarterly restore from R2.
7. **Delivery.** GitHub Actions builds once and promotes the same image dev → staging → prod; scoped deploy tokens
   per environment, required reviewers on prod, actions pinned to commit SHAs. Staging has prod's shape at the
   smallest sizes. Infrastructure is Terraform/OpenTofu, with DigitalOcean and Cloudflare in separate modules.

```mermaid
flowchart TB
  U[Users and agency admins] --> CF[Cloudflare: WAF, TLS, CDN, Access]
  CF -->|origin secret header| API[api x2-3]
  CF -->|Access + MFA| ZI[Zitadel]
  subgraph DO[DigitalOcean App Platform, EU, private network]
    API
    W[worker x1]
    M[migrate pre-deploy job]
    ZI
  end
  API --> PG[(Postgres 17 + standby: app DB, identity DB)]
  W --> PG
  M -->|owner role| PG
  ZI --> PG
  API --> R2[(R2 EU: files, nightly backups)]
  GH[GitHub Actions] -->|one image| REG[Registry] --> DO
```

## Cost (monthly, list prices, to confirm before purchase)

| Stage | Monthly |
|---|---|
| MVP: api, worker, 1 vCPU / 2 GB database, Zitadel Cloud free | ≈ €50–75 |
| Prod: api ×2–3, worker, self-hosted Zitadel ×2, 2 vCPU / 4 GB database + standby | ≈ €170–225 |
| Prod + staging | ≈ €210–270 |

Capacity is an estimate until a load test on staging (200 tenants, RLS and policy filters on): about 100–200 tenants
and 1,000–3,000 concurrent users on the MVP database; the database is the first limit.

## Alternatives

- **Azure Container Apps + Flexible Server:** the same shape, about €100–350 depending on the database tier; kept
  as the target when a buyer requires Microsoft or an Azure tender.
- **Hetzner:** the cheapest, but Postgres would be self-managed on VMs.
- **Cloudflare only:** no managed Postgres; Workers do not run this server as it is.
- **Firebase Authentication:** close to free, but accounts cannot be pinned to the EU, MFA and per-tenant pools need
  the paid tier, and the identity integration would be rewritten.
- **Separate identity cluster from day one:** about €28 more for isolation that buys little at this size.

## Consequences

- One image and env-only configuration keep the move to another host to one Terraform module.
- DigitalOcean, Cloudflare, Grafana Labs and GitHub are US sub-processors (the CLOUD Act applies): a sub-processor
  list with regions, signed DPAs and a DPIA for minors' data are needed before selling. An EU-owned host (Scaleway,
  OVH, Hetzner) stays the documented fallback.
- On the shared cluster, a database outage takes sign-in down with the app.
- CI minutes on the free plan do not last a month at the current pace: caching, path filters, or a self-hosted
  runner.

## Enforcement

Before real tenant data (the pilot gate):

- a CI test asserts the app role's properties (no `BYPASSRLS`, not superuser, not owner);
- a CI test proves a pooled connection never carries another tenant's context;
- the app refuses requests without the origin header;
- the database's trusted sources are checked in the Terraform plan;
- `/readyz` fails on an invalid pack;
- a restore drill is recorded.

## Open items (infrastructure code, `infra/`)

- **State backend:** to be chosen with the owner before the first plan. It must be private, in the EU, encrypted
  (plus OpenTofu client-side state encryption: the state holds App Platform secrets and the origin header values),
  locked against concurrent writes, and versioned. Candidates: an S3-compatible bucket (Cloudflare R2 EU or
  DigitalOcean Spaces) with OpenTofu's lockfile locking, once its locking is confirmed on that store.
- **Zone rulesets:** Cloudflare has one ruleset per phase per zone, so the WAF managed rules and the origin header
  rule are owned by one root for the zone (`infra/envs/zone`), not by each environment; one domain per environment
  was the alternative.
- **App in the VPC:** until App Platform's VPC egress is wired in `infra/`, the app reaches the database on its public
  endpoint with `sslmode=verify-full`, the firewall trusting only the app (point 3's "private network" is not met yet).
