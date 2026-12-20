# Findings: kgread/tutor-school-name

Same columns as [lessons.md](../lessons.md). G-PCB-17, from the prewalk (20 Dec), stacked on G-PCB-15.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-tutor-school-name-1 | A tutor saw a dash for the school of each pair they deliver: the pair's `site_label` is a stored copy of the school's name, masked by the reader's view of the school, which a tutor may not read | As kgread-provider-party-names-1, for reference labels: a name that belongs with a row a reader may read is a `read: kernel` label, the target's display only, within the target's `access.summary` (checked at load) | `planning_server.rs` `a_tutor_reads_the_school_name_of_the_pairs_they_deliver`; `tests.rs` `a_label_copying_a_field_is_checked`; mutations `kgread-label-read-kernel*` | 004 | enforced |
