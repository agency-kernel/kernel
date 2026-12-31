# Findings: ksrc/figures

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "figures".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-fg-1 | The share of feedback sent was written over the feedback itself. Managers never see a draft, so theirs read 100% whatever was missing. | A share is taken over records its readers all see: when the missing part is hidden from them, count over what it belongs to (the sessions held), never over the hidden records. | crates/server/tests/metrics.rs `the_dashboard_figures_equal_a_hand_count` | 025 | enforced |
| ksrc-fg-2 | An average of an attendance rate needs a number no column holds. | A figure over a count, a ratio or an age reads it as the list shows it, under the reader's own view of each related row; a percentage has an average, never a sum. | crates/server/tests/metrics.rs `a_figure_over_counts_reads_them_as_its_reader_does`; mutations `percentages-not-summed`, `levels-not-measured` | 025 | enforced |
| ksrc-fg-3 | A count of staff over their memberships would count someone twice who covers two sites, and go on counting them once their role has ended. | A figure over memberships counts distinct people, and only roles that have not ended. | crates/server/tests/metrics.rs `leavers_members_and_activities_are_counted_by_hand`; mutations `members-each-once`, `members-of-today` | 025 | enforced |
| ksrc-fg-4 | The share of sessions with their feedback read 0% to a remote coordinator, who may see no feedback, and to everyone once its module was off (review #663); a share told by a count did the same (review of the pack). | A share whose part asks about records the reader may never see, or counts them, has no value; 0 is said only of what they could have seen. | crates/server/tests/metrics.rs `the_dashboard_figures_equal_a_hand_count`; mutations `share-of-the-unseen`, `share-by-an-unseen-count` | 025 | enforced |
