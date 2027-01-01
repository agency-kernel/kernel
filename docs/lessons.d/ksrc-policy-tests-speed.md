# Findings: tests that change an agency's policies (ksrc/policy-tests-speed)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-policy-tests-1 | `a_filter_the_pack_broke_is_left_out_and_its_place_is_told` ran into the shard's time limit twice: 53 of its 60 s locally were one line of set-up, `publish_policies`, which translates the whole set for every role it names. | A test that is not about publishing policies stores the changed set as a published version (`set_policies` in `tenant_fields.rs`) and lets the request compile it; a set that does not compile refuses every read, so such a test cannot pass by accident. | review | 004 | convention |
