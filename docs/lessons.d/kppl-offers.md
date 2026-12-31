# Lessons of what an agency may give away

Same columns as [lessons.md](../lessons.md). Lane K-PPL, fx-rights-table.

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| offers-1 | An agency's own grants were held to names, roles and a valid union, not to how much they gave: any role could be given any record type | What a tenant may give away is a closed list of the pack, and what the list does not name is refused | `an_overlay_grant_is_refused_by_name`, `an_upgrade_that_breaks_a_stored_grant_is_reported_naming_it`; mutations `kppl-offer-*` | 004 | enforced |
| offers-2 | A limit asked only when a grant is published leaves the ones stored before | A limit on what is stored is asked again where it is applied | `a_broken_overlay_refuses_its_tenant_and_its_admin_repairs_it`; mutation `kppl-offer-applied` | 004 | enforced |
