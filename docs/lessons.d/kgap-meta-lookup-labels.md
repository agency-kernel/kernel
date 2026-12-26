# Findings: kgap/meta-lookup-labels

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-meta-lookup-labels.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-meta-lookup-labels-1 | The meta named a field's label column from stored labels only, and its read model listed no lookup: a membership's person showed as a bare id, and a filter panel drew nothing for a school's city. | A field's `label_column` is its stored label, else a lookup on it that shows the target's display (never a lookup of another `field`); the read model lists every lookup (`kind: lookup`, its field's own type, `of`, its entity only while that module is on). | `crates/server/tests/people.rs` `the_meta_lists_lookups_and_their_labels`; mutations `kgap-meta-lookup-labels-label`, `-read` | - | active |
