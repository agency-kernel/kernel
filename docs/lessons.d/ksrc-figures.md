# Findings: ksrc/figures

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "figures".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-fg-2 | An average of an attendance rate needs a number no column holds. | A figure over a count, a ratio or an age reads it as the list shows it, under the reader's own view of each related row; a percentage has an average, never a sum. | crates/server/tests/metrics.rs `a_figure_over_counts_reads_them_as_its_reader_does`; mutations `percentages-not-summed`, `levels-not-measured` | 025 | enforced |
