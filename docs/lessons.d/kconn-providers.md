# Findings: kconn/providers

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-channels-offer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| providers-1 | A provider was named in six places of the server; one forgotten would have been found by the first agency to connect it | What several places must agree on is one list they all read, and a test refuses a seventh place | `no_other_place_makes_a_provider`, `every_adapter_is_in_a_list` | 037 | enforced |
