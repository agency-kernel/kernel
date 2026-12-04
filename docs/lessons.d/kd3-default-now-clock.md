# Findings: kd3/default-now-clock

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane KD3, G33 (inbox kd3, KG-MOB item 3). Test `a_default_now_follows_the_tenants_clock` (server, commands);
mutation in `tests/mutations.d/kd3-default-now-clock.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kd3-13 | A blueprint `default: now` timestamp (a learner's or a feedback's `created_at`) took the database's `now()`, while a command's `set: now` takes the request's clock: in a seeded, future-dated story (test clock moved) a feedback given "today" was stored at the real date and sorted before sessions it followed | The one blueprint insert (`insert_record`) stamps every kernel-owned `timestamp` with `default: now` with `clock.now(tenant)`, the tenant's test-clock shift included, as a kernel-set value (`derived`, never a caller's field). The one blueprint update (`apply`, plain updates and commands) stamps the kernel's `updated_at` with the same clock, so a change never goes before its create. The SQL default stays for rows written outside the kernel | `a_default_now_follows_the_tenants_clock` (the real time with no shift, the shifted time with the clock moved thirty days ahead, exactly the pinned time, in the answer and as stored; a change an hour later is stored an hour after its create); mutations `default-now-stamped-with-the-clock`, `update-stamped-with-the-clock` | 011 | enforced (tier 1) |
