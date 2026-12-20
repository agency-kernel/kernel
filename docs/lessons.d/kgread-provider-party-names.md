# Findings: kgread/provider-party-names

Same columns as [lessons.md](../lessons.md). G-PCB-15, from the walkthrough (row 8).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-provider-party-names-1 | A session's provider saw dashes for their pupils' names: the participation's name was a lookup read under the reader's view of the directory, which a tutor or volunteer may not read | A name that belongs with a row a reader may read is a `read: kernel` lookup: the target's display only, and only a display within the target's `access.summary` (checked at load) | `planning_server.rs` `participations_name_their_party_and_session`; `tests.rs` `a_lookup_matches_and_shows_no_internal_field`; mutations `kgread-lookup-read-kernel`, `kgread-lookup-read-kernel-summary`, `kgread-lookup-read-kernel-display-only` | 004 | enforced |
| kgread-provider-party-names-2 | Review (rev1 #143): read as the kernel, the lookup lost the tenant condition its view residual carried, and no test pinned the lookup's own tenant clause (row-level security alone hid a removed clause) | A lookup or join that reads without the reader's view is tested across agencies with the same user id, and once more with the table's policy relaxed in the test's own database, so its own tenant clause is what is checked | `planning_server.rs` `participations_name_their_party_and_session`; mutation `kgread-lookup-read-kernel-tenant` | 004 | enforced |
