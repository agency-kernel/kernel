# Findings: kd4/role-labels

Same columns as [lessons.md](../lessons.md). G106: the admins page shows role names, not codes.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rl-1 | `membership.role` was plain text, so meta had no value labels and admin pages showed role codes. `options` would have closed the list: a database CHECK and a write refusal on tenant data (ADR 004), breaking rows and probes that hold other roles | `rules.value_labels`: names (`option.<entity>.<field>.<value>`, en and fr) for known values of an open text field, served by meta as the field's options and by CSV export; no CHECK, no write refusal (reach still decides who grants what); refused at load beside `options`, on a non-text field, or for a value listed twice | `memberships_edge.rs` `every_listed_role_has_a_name`, `the_membership_export_names_each_role`; `manifest` `value_labels_name_values_of_an_open_text_field`; mutations `membership-role-labels`, `meta-value-labels`, `export-value-labels`, `value-labels-open-text-only`, `value-labels-text-only`, `value-labels-once` | 004 | enforced |
