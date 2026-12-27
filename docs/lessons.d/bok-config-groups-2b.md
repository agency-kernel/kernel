# Lessons of bok/config-groups-2b (row k-config-groups part 2b: overlapping groups refused at publish)

| id | Lesson | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| cg2-5 | Overlap checked only when groups change misses the case where the org tree moved under them | Publish checks every pair of groups against the tree as it is then, whatever the publish changes; a read that still finds two disagreeing groups fails closed | tests::config_groups groups_a_unit_move_makes_overlap_fail_closed_at_read_and_publish; mutations bok-cg-overlap-at-every-publish, bok-cg-read-fails-closed | 011 | open |
| cg2-6 | "Can both apply" is easy to read as "condition on the same thing": a dimension only one group names, or two role lists, still let one context match both | Overlap: a dimension only one names does not separate; audience always overlaps; units overlap when one is inside the other; pairs are formed per key, never over every value | tests::config_groups two_groups_that_can_both_apply_and_disagree_are_refused; mutations bok-cg-one-sided-dimension, bok-cg-audience-overlaps, bok-cg-unit-nesting, bok-cg-publish-checks-overlap | 011 | open |
