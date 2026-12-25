# Findings: kgap/person-level-labels

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-people-list-fields (G-PCW-26).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-person-level-labels-1 | A person's school level and programme (`individual.level_id`, `programme_id`) read as bare ids in the read model, though the lists of ids beside them had names (`level_labels`, G-PCA-6) and a session had its `programme_label`. | A reference a list shows gets a lookup of its target's name, sortable, read under the reader's own view of the target (null for one they may not see), as `occurrence.programme_label` does. | `crates/server/tests/ref_lists.rs` `a_person_s_level_and_programme_read_as_names` (PERSON LABELS: …) | - | enforced |
