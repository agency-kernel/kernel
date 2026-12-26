# Findings: kform/popup-tenant-doc

Same columns as [lessons.md](../lessons.md). Lane K-FORM.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-popups-tenant-1 | A condition an agency types was parsed before its length was compared, and the CEL parser recurses: a few hundred nested brackets, or a chain such as `1+1+1`, overflow the stack, which aborts the process for every tenant (review; no route reached it yet) | An expression a tenant may write passes `cel::bounded` (its length, and a weight for all that can nest) before any parse | `a_condition_too_deep_or_too_long_is_refused_unparsed`; mutation `kform-popup-condition-depth` | 036 | enforced |
| kform-popups-tenant-2 | The check of internal fields named `person.<field>` only: `person['notes']` and `[person][0].notes` passed (review) | Where a load check reads field names from an expression, any other use of that variable is refused | `popups_are_checked_at_load`; mutation `kform-popup-person-whole` | 036 | enforced |
