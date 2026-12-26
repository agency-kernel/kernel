# Findings: bok/packs-versions-route

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row bo-packs-versions, the operator route (orchestrator #172 Q2): `GET /v1/platform/packs` and its dry run.
Tests in `crates/manifest/tests/external_packs.rs` and `crates/server/tests/platform.rs`; mutations in
`tests/mutations.d/bok-packs-route.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pvr-1 | A pack has no version field and a candidate had no place in a running server, so an operator could not tell which pack runs or dry-run its next version on a tenant without an export | A pack's version is its id, origin (`built-in` or the entry's directory name, never a server path) and the digest of its own files; candidates come from `AP_PACKS_CANDIDATE_PATH`, validated at start, one per loaded pack, serving no tenant; the dry run reads the tenant's own config tables in one read-only operator transaction (refused for a tenant nobody has) and writes nothing, no audit row, like the other operator reads of one tenant's config | `a_pack_is_versioned_by_the_digest_of_its_own_files`, `a_candidate_is_the_next_version_of_a_loaded_pack`, `an_operator_reads_the_packs_and_dry_runs_a_candidate_on_one_tenant`, `a_tenant_token_opens_no_platform_route`; mutations `bok-packs-unknown-tenant`, `-reads-tenant-values`, `-reads-tenant-draft`, `-origin-name`, `-digest-content`, `-candidate-loaded` | 029 | enforced |
| pvr-2 | Not built: an export route; a candidate still cannot change the core registry (its core files are the built-in ones); a tenant whose unit values pass one list read is refused rather than read in pages; the route's test proves the reads of the tenant's values and draft, its live overlay (a hidden field the candidate drops is stale) and the refusal of an external pack no tenant runs, not of its unit values (with the core registry shared, no unit key can give a finding yet) | A pack's key, range or scope change comes with a platform release; page the read if a tenant ever holds that many unit values | — | 029 | open |
