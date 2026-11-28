# Findings: feat/infra-envs (OpenTofu envs for ADR 027)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| infra-envs-1 | A non-prod environment reachable without Access would expose an unfinished build and its test data on a public hostname | Non-prod envs put their whole hostname behind Access with MFA by default (`access_whole_host = true`); prod protects listed admin hostnames only; Access with nobody allowed fails the plan | `access_whole_host` defaults in `infra/envs/*/variables.tf`; the precondition on `cloudflare_zero_trust_access_policy.allow` | 027 | planned |
| infra-envs-2 | The origin secret must be the same value at the edge and in the app, or every request is refused (or the check is dropped to "fix" it) | Each environment's value goes to its api (`origin_header_value`, api only) and, keyed by its hostname, to the zone root's rule (`origin_header_values`), from the same secret store entry | `infra/envs/*/main.tf` and `infra/envs/zone` wiring, reviewed; the app-side refusal test of ADR 027 Enforcement | 027 | planned |
| infra-envs-3 | (review 7) Staging had no standby while ADR 027 point 7 gives it prod's shape, so a failover would first be exercised in prod | Staging keeps prod's shape at the smallest sizes, standby included; its cost is labelled an estimate | `db_node_count = 2` default in `infra/envs/staging/variables.tf`; README cost table | 027 | planned |
