# Deploying (ADR 027)

`.github/workflows/deploy.yml` builds one image per commit and promotes the same digest dev, staging, prod.
**Nothing deploys yet.** The workflow runs only by hand (`workflow_dispatch`, no push trigger), and every deploy job is
skipped unless the repository variable `DEPLOY_ENABLED` is `true` and the run is on `main`. With the variable unset, a
run only builds the image (to check the Dockerfile) and pushes nothing.

## How it flows

1. `build`: `docker build`, tag `ghcr.io/<owner>/<repo>:<commit sha>`, push once with the run's `github.token`
   (`packages: write`), record the digest.
2. `dev`, then `staging`, then `prod` (each needs the one before). Each one:
   - checks the digest looks like `sha256:<64 hex>`;
   - pins that digest in the environment's App Platform app (service `api`, worker `worker`, job `migrate`), merging into
     the existing `image` object so its `registry_credentials` stay;
   - waits for the deployment that carries the digest in all three roles (an older active deployment never passes;
     no new deployment is a failure). `migrate` is a `PRE_DEPLOY` job, so App Platform runs it before `api` and
     `worker` roll out and fails the deployment if it fails;
   - checks `GET <APP_URL>/readyz`, retrying for about two minutes.
3. `prod` pauses for the approval of the environment's required reviewers.

There is no retag: the digest is the promotion. The image picks its role at run time: the entrypoint runs
`server --role <role>` for `api`, `worker` and `migrate`, taking the role from the first argument (`api`,
`--role api` or App Platform's `server --role api`) or else `AP_ROLE`, the variable the binary reads. Anything else
exits 64 (`crates/fitness/tests/entrypoint.rs`).

## Schema changes

The `migrate` job applies `crates/kernel/migrations/*.sql` in file-name order and records each one with its SHA-256
in `kernel_migrations`; it refuses a recorded migration whose text changed, a recorded name it does not know, and a
pending migration below the newest applied one (GO2, `crates/kernel/src/migrate.rs`). So **a migration never
changes once it lands on main**, `0002_tenant_tables.sql` included: it was generated from the blueprints until
now and is frozen as it is.

The blueprints still say what the tenant tables are. The generator writes the schema they want to
`crates/kernel/generated/tenant_tables.sql`, which is **not a migration** (nothing applies it to a deployed
database). To change the schema:

1. Change the blueprint (or the kernel catalog) and run `tools/regen.sh`. With no new migration it stops with
   `schema changed: add migrations/NEXT_<name>.sql` (the same message from `cargo test -p kernel generated`), and
   writes nothing. This early check is advisory: it only looks at whether a migration was added, not at what it
   does.
2. Add `crates/kernel/migrations/NEXT_<name>.sql` (a placeholder: `<name>` lowercase letters, digits and `_`; the
   list `MIGRATIONS` is the folder, read by `crates/kernel/build.rs`) and run `tools/regen.sh` again: it rewrites the
   generated schema, whose header still names main's newest numbered migration. Never pick a number: the merge queue
   numbers the placeholder when the branch lands (main's newest + 1, `tools/merge-queue/renumber.py`), renames it,
   appends its checksum to `crates/kernel/generated/migrations.lock` (a placeholder is never locked) and rewrites the
   header, all in the merge commit it tests and lands. A placeholder sorts after every numbered migration and before
   9999, so the branch's own tests run it in the place it will land. A placeholder never ships: the kernel's build script refuses
   one in a release build (the deploy image) and in a build of main, and the `migrate` role refuses one at run time
   (`KERNEL_ALLOW_PLACEHOLDERS=1` only for a local database).
3. **The hard stop** is `cargo test -p kernel migration_schema` (Postgres). The merge queue and the nightly run
   it; pull request CI does not (no database there), so run it before handing over (`tools/lanes/check.sh` with
   `KERNEL_TEST_DB` set). It builds two databases and compares their catalogs (relations with owner and RLS flags,
   columns, types, defaults, constraints, indexes, policies, table, column, function and schema privileges,
   default privileges, every function with its body and owner, triggers, views, rules, inheritance, types,
   publications, event triggers, extensions, role settings), in every schema that is not a system one, not the
   text:
   - migrated: the ledger script, 0001, 0002, an own-schema placement `t_probe`, every later migration, 9999;
   - generated only: 0001, `generated/tenant_tables.sql`, the same placement. Neither the ledger script nor 9999:
     both run as the owner on every deploy, so whatever they do beyond reaching placements shows as a difference.

   Every line of the generated-only catalog must be in the migrated one unchanged, in `public`, in `t_probe` and in
   any other schema (a migration that creates a schema named after the owner, which `"$user"` puts first on its
   search path, or sets a role's `search_path`, shows as a difference; 9999 and the tenant context also call
   `public.kernel_create_tenant_schema`, `public.tenants` and `public.tenant_ctx` by their schema).
   The migrated one may add nothing else but plain CHECK constraints (no function call) on a table the generated
   schema has: the closed lists the generator does not express, as in 0003–0006. Any other line, such as a new
   table or policy, a view, a function, a weaker `kernel_protect`, a new grant on `tenants` or a replaced
   `current_tenant()`, fails unless it is listed, with its exact definition and a reason, in the short reviewed
   list `ALLOWED` in `crates/kernel/src/tests/migration_schema.rs` (today: the ledger's table, and the environment
   CHECK that 0003 replaced). Tenant tables come only from the generator. `each_planted_change_to_the_wall_is_reported`
   plants each of these on a copy of the migrated database, and through the ledger and 9999 scripts themselves.
4. Own-schema placements (ADR 003) must get the change too. 9999 runs on every deploy and, for each placement,
   first adds the columns a migration added to a public table the placement already has, then calls
   `kernel_create_tenant_schema` (missing tables, indexes, CHECK constraints, which may use those columns). So a new
   table means: create it, `SELECT kernel_protect(...)`, and replace `kernel_create_tenant_schema` with the body the
   generator now writes; a new nullable or defaulted column needs nothing more. Any other change to an existing
   table (a type, a default, a policy, a grant) the migration applies to every placement itself:

   ```sql
   DO $$ DECLARE s text; BEGIN
     FOR s IN SELECT DISTINCT schema_name FROM tenants
              WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
       EXECUTE format('ALTER TABLE %I.jobs ALTER COLUMN attempts SET DEFAULT 1', s);
     END LOOP;
   END $$;
   ```

   The `t_probe` placement of step 3 fails the test when a migration forgets one.

Follow expand → migrate → contract: during a rolling deploy the old image runs on the new schema, so a migration
adds (nullable or defaulted columns, new tables, indexes) and a later release removes what nothing reads any more.

**Go-live check: the owner that runs migrations must not be a superuser or `BYPASSRLS` on a deployed
database.** Migrations and 9999 run as that owner; the app role is checked at start-up (`check_app_role`), the owner
is not, and an owner with either attribute would make any function it owns, or any slip in a migration, a way past
RLS.

A landed migration never changes. `generated/migrations.lock` fails `cargo test` as soon as a locked migration's
text changes or a new one sorts before a locked one, and `tests::migration_lock::landed_migrations_are_unchanged_against_the_base`
checks against the commit the change lands on (the merge's first parent in CI): no migration file of the base is
modified, deleted or renamed (9999 is repeatable and exempt), and the base's lock lines stay the first lines. Two
branches with a placeholder each never conflict on numbers: the queue numbers each when it lands, in landing order
(lane P1). A branch that still carries a placeholder whose name or text already landed (a stale branch) is refused
by the queue (`unnumbered`): rebase on main and drop it.

### Landing this change after a branch that still regenerated 0002

A branch merged before this one may have regenerated 0002 under the old rule (the people directory, kernel#36).
Rebasing onto it:

1. Take main's `0002_tenant_tables.sql` (never merge it by hand).
2. Delete `crates/kernel/generated/tenant_tables.sql` and `crates/kernel/generated/migrations.lock` (the lock is not
   on main yet, so it is rewritten whole; removing only the 0002 line would put 0002 after the locked 0003, which
   the lock refuses), then run `tools/regen.sh`.
3. Check that 0002's statements equal the generated schema byte for byte (everything after each file's leading
   comment lines). Never add a placeholder 0007 to get past the check.
4. Change only 0002's leading comment to say it is frozen. The base check allows this once: only while main has no
   lock, and only when the statements are unchanged (`header_only_change`).
5. Run the database tests again (`migration_schema`, `migration_lock`, `app_role`).

## What the owner creates (names only)

Repository variable: `DEPLOY_ENABLED` (set to `true` only when deploying is wanted).

GitHub Environments `dev`, `staging`, `prod`. On **all three**: "Deployment branches: main only" (a manual run from
another branch could otherwise edit `deploy.yml` and reach the environment's secrets). On `prod`: required reviewers
and "Prevent self-review". In each one:

| Kind | Name | Holds |
|---|---|---|
| Secret | `DO_APP_TOKEN` | DigitalOcean token scoped to that environment's app only |
| Variable | `DO_APP_ID` | id of that environment's App Platform app |
| Variable | `APP_URL` | public base URL of that environment (the workflow adds `/readyz`) |

Also: the three apps themselves (Terraform, ADR 027) with components named `api` (service), `worker` (worker) and
`migrate` (job, kind `PRE_DEPLOY`), each started with its own role (`server --role <role>`). They pull from GHCR
with a read-only credential kept in the app spec (`registry_credentials`); GHCR tokens cannot be scoped per tag or per
environment, so keep that credential read-only and out of GitHub. The workflow refuses to roll out when the spec lacks one of the three
components. Third-party actions are not used, so none need pinning.

The `api` component also needs `AP_CLIENT_ADDRESS_HEADER` (`config/env.yaml`): the header in which the edge passes
the client's address, which keys the invitation redeem limit. With Cloudflare in front of App Platform, set it to
`CF-Connecting-IP`: Cloudflare sets that header to the address that connected to it, replacing any value the client
sent, and the origin check (`AP_ORIGIN_HEADER`) refuses requests that did not come through Cloudflare. Do **not** use
`X-Forwarded-For` on that topology: the client may send its own values, and with two proxies in the path its last value is
whatever the last proxy appended, which need not be the client's address. The `api` does not start when the variable is missing,
empty or not a header name, and refuses a redeem that arrives without the header, or whose value is not an IP address
(`edge.client_address_missing`, 503, logged) rather than putting every such client in one limit window.

**Platform operators (ADR 029).** The `api` component opens `/v1/platform/*` when `AP_OIDC_OPERATOR_AUDIENCE` names
the operator project at the identity provider: a project of its own, with its own application, that only operators are
granted, whose sign-in policy requires a second factor (an access token does not say whether one was used, so the
provider enforces it). It must differ from `AP_OIDC_AUDIENCE`, or the `api` does not start. The app role cannot add
an operator by itself, so the database owner adds the first **two** platform admins (one alone can confirm nothing),
with the subject ids the provider shows for their accounts:

```sql
INSERT INTO platform_operators (id, issuer, subject, email, role)
VALUES (gen_random_uuid(), '<AP_OIDC_ISSUER>', '<subject id>', '<email>', 'platform_admin');
```

Everyone after them is invited in the console by one platform admin and confirmed by another, and needs an account in the
operator project whose verified email is the invited one. Two platform admins always remain; if both are lost, the
database owner adds one as above.

**Sign-up with a password or Google (f-self-signup, ADR 006).** A person who signs up creates their account at the
identity provider; the platform takes only its token. Nothing of this is kernel code or a platform variable: it is the
identity server's own configuration, set in its console or through its API (never patched, ADR 006).
- Login policy of the organisation the platform's project belongs to: allow sign-in with a user name and password,
  allow people to register themselves, and keep email verification on: a sign-up request is filed only for an email the
  provider marks verified (`identity.signup_email_unverified` otherwise). Set the password complexity and lockout the
  agency wants there.
- Google: create an OAuth client of type web application in Google's console, with the identity server's callback URL
  as its redirect; add a Google identity provider in the identity server with that client's id and secret (they stay in
  the identity server, never in this repository or the platform's environment), allow account creation through it,
  and show it on the login page.
- Then each agency, in its settings: `identity.self_signup` on, `identity.terms_version` and `identity.terms_url`, and,
  to let some requests in without a coordinator, the request types in `identity.signup_opens` (empty: every request
  waits for an accept).

**Suspending a tenant with its own database.** The tenant is closed in its own database first, then in the shared one the
operators' list reads. If the run stops between the two, the tenant is closed but the list still says open: ask for the
suspension again.

`crates/fitness/tests/deploy_gate.rs` (part of `cargo test`) fails if `deploy.yml` gets any trigger besides
`workflow_dispatch`, or a job with an `environment:` loses its `DEPLOY_ENABLED` and `main` condition.

## Lock slots

A write that names a person holds one advisory lock for each id they go by until it commits (ADR 048 point 7), so an erase
cannot start in the middle. Postgres has `max_locks_per_transaction` × `max_connections` slots for the whole server: 64 × 25,
so 1600, on the smallest size. The largest transaction is one chunk of a bulk command or an import, `bulk.chunk_items` rows
(50 by default): a few hundred slots. Before a platform or a pack raises that key above 200, raise
`max_locks_per_transaction` too; short of slots, Postgres refuses the chunk ("out of shared memory") and writes none of it.

## Bumping base images

The Dockerfile pins `rust` and `debian` by version and digest. To bump: pull the new tag, read its digest
(`docker buildx imagetools inspect <image>:<tag>`), replace tag and digest together, build, and review the diff.

## Gaps (found while building this; the workflow cannot hide them)

- The server still uses development authentication (`DevAuth`); production identity (Zitadel) is separate work.
- The DigitalOcean calls (`PUT /v2/apps/<id>`, deployment polling) were written from the API reference and never run
  against a real app; the first deploy to dev is their test.
- The image build was checked here only in parts (network limits in this environment): the same `cargo build` command
  built the binary, and the run stage with the entrypoint was built and run. Run the workflow once with the variable
  unset to see the full build on a runner.
