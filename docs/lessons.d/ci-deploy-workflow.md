# Findings: ci/deploy-workflow

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| deploy-1 | ADR 027 assumes roles `api`/`worker`/`migrate` and `/readyz` in the binary; neither exists, so a deploy workflow would pass only by faking them | A deploy path never papers over a missing capability: the entrypoint refuses unimplemented roles and the pipeline checks `/readyz` | Entrypoint run with `worker`, `migrate` and an unknown role exits 64 (run by hand for this branch); the `/readyz` step fails on a server without the route. No automated check yet | 027 | planned |
| deploy-2 | A deploy workflow added before the owner's yes could deploy by accident | The workflow has only `workflow_dispatch`, and each job with an `environment:` needs `vars.DEPLOY_ENABLED == 'true'` and the `main` ref | `crates/fitness/tests/deploy_gate.rs`: the real file, plus planted workflows (extra trigger, no flag, no main, no `if`). Fails with the condition or the trigger change | 027 | enforced |
| deploy-3 | Review of the first version: the image pin replaced the whole `image` object (dropping `registry_credentials`), polling could accept an older ACTIVE deployment, and a branch could run an edited workflow against environment secrets | Merge into the image object; wait only for a deployment whose spec carries the digest; environments allow `main` only (docs/deploy.md) | The pin was run with `jq` on a spec with credentials (kept, tag dropped); the deployment-digest filter is in the action. No automated check for these two yet; the branch rule is a GitHub setting | 027 | planned |
