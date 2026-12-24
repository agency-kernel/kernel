# Lessons from bo-tenant-create (ADR 029)

| Rule | Check | Status |
|---|---|---|
| A path that makes the first administrator adds no exception to the invitation check: the new membership itself vouches, so the redeem stays one rule. | `the_invited_person_alone_becomes_the_first_administrator` | test |
| A many-step create is tested with a refusal from its last step, counting every table it writes. | `a_refused_tenant_leaves_nothing_behind` | test |
