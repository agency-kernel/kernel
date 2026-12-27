| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| school-department-1 | A field read from another was typed by hand, so the two disagreed | A value another field already says is read by the kernel on every write path (`coded`), and a write that says otherwise is refused | `a_sites_department_is_read_from_its_postal_code`; mutations `kppl-coded-*` | 035 | enforced |
