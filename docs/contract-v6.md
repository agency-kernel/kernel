# Contract v6

- **Status:** frozen with the pilot-gate batch (ADR 027: roles, origin check, app role, worker drain), on top of
  [contract v5](contract-v5.md) (main's newest). One version for the whole batch.
- **Frozen files:** `contracts/v6/surface.txt`; `http.json` and `http-modules.json` are v5's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive, apart from one new struct field (worker drain, below): no existing route, envelope or code changed.

### Roles (`/readyz`)

Two reason codes the `api` role's `/readyz` answers (503):

| Code | Params | When |
|---|---|---|
| `ready.database_unreachable` | `database` | a database pool does not answer (or the 2 s wait ran out) |
| `ready.migrations_behind` | `migration` | a migration of this build is not recorded with its checksum in `kernel_migrations` |

Only the shared database gates readiness. A dedicated database that is not ready leaves `/readyz` at 200 and is
listed under `degraded`: `{"status":"ready","degraded":[{"database":"<key>","code":"<one of the codes above>","params":{...}}]}`.

Clients and probes that read `/readyz` can rely on these codes.

### Origin check

One reason code. `edge.origin_refused` (403, no params): the `api` role refuses a request without exactly one value
of the edge's origin header equal to its secret. Clients behind the edge never see it; a request to the platform's
own address does.

### App role

One reason code. `ready.app_role_refused` (503, `database`): `/readyz` refuses to report ready while a database is
reached as a role row-level security does not hold (superuser, `BYPASSRLS`, an owner, a role with `CREATE` on the
database or a schema, or a role that can `SET ROLE` to one), on any database, dedicated ones included. Deployments
must connect the api and worker as the restricted app role.

### Worker drain

The worker's drain on SIGTERM adds to the job runner's interface:

| Shape | Change |
|---|---|
| `RunReport` | new field `released: usize`: claimed jobs given back unrun because the runner was asked to stop |
| `Automations::with_stop(Stop)` | new: the runner stops claiming and starting jobs once the shared `kernel::Stop` is requested |
| `Automations::release_held()` | new: gives back every job this runner still holds, per tenant |

Code that builds a `RunReport` with a struct literal must add `released` (or use `..Default::default()`); no module
does. A runner without `with_stop` behaves as before.

## Who must follow

Nobody has to change code beyond what each section says. Everything else is as in v5.
