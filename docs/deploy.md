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

`crates/fitness/tests/deploy_gate.rs` (part of `cargo test`) fails if `deploy.yml` gets any trigger besides
`workflow_dispatch`, or a job with an `environment:` loses its `DEPLOY_ENABLED` and `main` condition.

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
