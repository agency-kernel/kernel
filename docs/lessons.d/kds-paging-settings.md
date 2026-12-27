# Findings: lane K-DS (kds/paging-settings, ds-paging-web)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-ps-1 | The metadata announced the agency's largest page (up to 1000) while a list also stops at the platform's (500): a client paging by it skipped 100 rows in 620 | The largest page announced is the one a list really gives, the smaller of the agency's and the platform's; no size is above it | `crates/server/tests/settings.rs` "THE LARGEST PAGE IS THE PLATFORM'S WHEN THAT IS SMALLER", "NO PAGE SIZE ABOVE THE LARGEST PAGE" | - | enforced |
