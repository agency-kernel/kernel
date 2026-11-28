# Infrastructure (ADR 027)

OpenTofu code for the hosting topology of [ADR 027](../docs/decisions/027-hosting-topology.md): DigitalOcean App
Platform and Managed Postgres behind Cloudflare. Terraform-compatible; the commands below use `tofu`.

**Nothing here is applied without the owner's explicit yes.** Every resource costs money or touches a real
account. Agents and CI never run `tofu apply`, never create accounts or tokens and never hold real credentials; CI
only formats, validates and lints (`.github/workflows/infra.yml`, no plan).

## Layout

| Path | What |
|---|---|
| `modules/do-app` | App Platform app: `api` (2–3 instances, readiness on `/readyz`), `worker` (1), `migrate` (pre-deploy job; a failure stops the deploy), all from one image tag; Managed Postgres 17 (`db_node_count = 2` adds the standby), the app database, a PgBouncer pool in transaction mode bounded by the cluster's connection limit, a firewall that trusts the app and listed addresses only; optionally the account's container registry. The cluster and the registry have `prevent_destroy`. |
| `modules/cloudflare-edge` | Per environment: proxied DNS records to the app's origin hostname and Cloudflare Access with MFA for the listed hostnames. |
| `modules/cloudflare-zone` | Once per zone: the WAF managed rulesets (default: the free managed ruleset) and the late Transform Rule that sets the origin header, one rule per environment hostname with that environment's value. |
| `envs/{dev,staging,prod}`, `envs/zone` | One root per environment wiring `do-app` and `cloudflare-edge` (sizes, standby and Access as variables, defaults below), and one root for the zone's rulesets. |

### One zone, one owner of its rulesets

Cloudflare allows one entrypoint ruleset per phase per zone. If each environment root deployed its own WAF and
Transform rulesets on the shared zone, the last apply would overwrite the others: an environment would lose its
origin header and the app would refuse every request. So the zone-level rulesets live in `modules/cloudflare-zone`
and only `envs/zone` applies it, with every environment's hostname. The environment roots own DNS and Access only.
The other option, one zone (domain) per environment, would cost a domain each and was not taken.

## Secrets

No secret is in code or in a `*.tfvars` file in git (`.gitignore` refuses `*.tfvars`, `*.tfstate*` and
`.terraform/`). Secrets are sensitive variables, set in the shell (`TF_VAR_...`) or by the deploy job's secret
store:

| Variable (`do-app`) | Who gets it | Example |
|---|---|---|
| `shared_secret_env` | api and worker | `DATABASE_URL` with the restricted app role (no `BYPASSRLS`, not superuser, not owner) through the pool, `sslmode=verify-full` |
| `api_secret_env` | api only | the origin header value (the worker serves no requests) |
| `migrate_secret_env` | migrate only | `DATABASE_URL` with the owner role, which only this job holds |

`origin_header_values` (`cloudflare-zone`) holds the same per-environment values, keyed by hostname, each at least 32
characters. A plan fails when one name is in two of the maps (`env` and the three secret maps).

Database roles are created by SQL, not by OpenTofu, so their passwords never enter the state. Values passed as App
Platform secrets and Transform Rule values are still in the state: see "State backend" below.

## Provider tokens

Tokens come from the environment of whoever plans (`DIGITALOCEAN_TOKEN`, `CLOUDFLARE_API_TOKEN`), never from a file,
one token per environment (ADR 027 point 7) and one for the zone root. Grant only these; check the names in each
console when creating the token, as providers rename scopes.

| Token | Scope | Permissions |
|---|---|---|
| DigitalOcean, per environment | custom scopes | `app`: create, read, update, delete; `database`: create, read, update, delete (cluster, database, pool, firewall); `vpc`: create, read, update, delete; `registry`: read (`create`, `update`, `delete` only for the environment with `create_registry`); `tag`: create, read |
| Cloudflare, per environment | the zone, plus the account for Access | Zone: DNS Edit, Zone Read; Account: Access: Apps and Policies Edit |
| Cloudflare, zone root (`envs/zone`) | the zone | Zone: Zone WAF Edit (the managed-rules phase), Transform Rules Edit (the late-transform phase), Zone Read |

No token has account-wide DNS, billing or member permissions.

## State backend

Not chosen yet: an open item of ADR 027 ("Open items"), decided with the owner before the first plan. Requirements:
encrypted at rest and in transit, plus OpenTofu's client-side state encryption (the state holds App Platform
secrets and the origin header values); locking (two plans never write at once); versioning (a bad apply can be
rolled back); EU region; private. Each root's `versions.tf` keeps a commented placeholder until then.

## Versions

OpenTofu is pinned to one patch version (`required_version`, and `tofu_version` in CI) and each provider to one
exact version in every module and root. `.terraform.lock.hcl` files are committed once a first `tofu init` has
been run with the owner (it records the provider checksums); until then the exact pins are what keeps two inits
the same. Update the versions together, in one change, with CI's validate run as the check.

## Environments and cost

Figures come from the ADR 027 cost table (monthly, list prices, **estimates to confirm before purchase**). This code
covers the App Platform and database part of them; Zitadel, R2 and monitoring are not here yet.

| Env | Defaults | Cost (estimate) |
|---|---|---|
| `dev` | api ×1 and worker on `apps-s-1vcpu-0.5gb`, database `db-s-1vcpu-1gb` without standby; creates the account's registry; whole host behind Access | Not in the ADR table: the smallest sizes, priced before it is created |
| `staging` | prod's shape at the smallest sizes (ADR 027 point 7): api ×2 and worker on `apps-s-1vcpu-0.5gb`, database `db-s-1vcpu-1gb` **with a standby** (`db_node_count = 2`); whole host behind Access | Estimate ≈ €40–45 from the ADR (the difference between "Prod" and "Prod + staging", €210–270); the standby node is on top of that and is priced before purchase |
| `prod` | api ×2 (up to 3) and worker on `apps-s-1vcpu-1gb`, database `db-s-2vcpu-4gb` + standby (`db_node_count = 2`); Access only for `access_hostnames` (admin consoles) | MVP stage (`db_size = "db-s-1vcpu-2gb"`, `db_node_count = 1`, Zitadel Cloud free): ≈ €50–75. Prod stage (these defaults plus self-hosted Zitadel ×2): ≈ €170–225 |
| `zone` | the zone's WAF managed rules and origin header rule, one rule per environment hostname | Free plan: €0 |

## Planning (only with the owner's yes)

A plan needs real provider tokens and creates nothing, but it is still only run by the owner or with their explicit
go-ahead, never by an agent or CI. The state backend must be configured first (see "State backend").

```sh
cd infra/envs/staging
export DIGITALOCEAN_TOKEN=... CLOUDFLARE_API_TOKEN=...      # this environment's tokens (see "Provider tokens")
export TF_VAR_origin_header_value=... TF_VAR_app_database_url=... TF_VAR_owner_database_url=...
tofu init
tofu plan -var image_tag=<tag> -var registry_name=<name> -var hostname=<host> \
  -var cloudflare_account_id=<id> -var cloudflare_zone_id=<id> -var 'access_allowed_email_domains=["<domain>"]'

cd ../zone                                                   # the zone token; every environment's value, by host
export TF_VAR_origin_header_values='{"<dev host>":"...","<staging host>":"...","<prod host>":"..."}'
tofu plan -var cloudflare_zone_id=<id>
```

Apply the zone root before an environment's app starts refusing requests without the header. Read each plan's
database firewall rules first (trusted sources: the app and listed addresses only, ADR 027 Enforcement).
`tofu apply` is the owner's step, after their yes on the cost.

## Checking locally (no account needed)

```sh
tofu fmt -check -recursive infra
for d in infra/modules/* infra/envs/*; do tofu -chdir="$d" init -backend=false && tofu -chdir="$d" validate; done
tflint --chdir=infra --recursive --config="$PWD/infra/.tflint.hcl"
```

## Not covered yet

- The app side: the role flag (`server --role api|worker|migrate`, see `run_command_format`) and refusing requests
  without the origin header (ADR 027 Enforcement) are not in the server yet; the env var names are inputs.
- **VPC:** the database is in a VPC but the app is not attached to it yet, so the app reaches the database on its
  public endpoint (TLS with `sslmode=verify-full`, the firewall trusts only the app). `db_host` and `db_pool_host`
  are the hosts to use today; the `*_private_host` outputs only work once the app is attached.
- **Lock files:** `.terraform.lock.hcl` for each root is committed after the owner's first `tofu init` (see
  "Versions"); until then the exact version pins hold.
- **State backend:** the encrypted remote backend is still to be picked with the owner (ADR 027 "Open items", see
  "State backend"); the `backend` blocks are commented placeholders.
- Self-hosted Zitadel (prod stage), R2 buckets and backups, Grafana and uptime checks.
