| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| grant-table-1 | 159 of the pack's 341 policies said only "role, actions, records, own units or agency", each written by hand | A right without a condition of its own is a row of `access/grants.d`, compiled at load to the permit | `a_grant_row_is_one_permit_per_role`, `a_grant_row_is_checked_at_load`; mutations `kppl-grant-*` | 004 | enforced |
