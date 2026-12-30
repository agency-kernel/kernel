# Findings: ksrc/draft-values

Same columns as [lessons.md](../lessons.md). Lane K-SRC, k-filter-values.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-drv-1 | A function gained an argument, and two older mutations whose replaced text calls it no longer compiled. `scripts/mutate.sh --check` compares texts only and stayed green, so two protections went unproven without a sign | Whoever changes a function's signature searches `tests/mutations.d` for its name, corrects the replaced texts and runs those entries | review question; the entries filter-enabled-free-search and filter-enabled-no-grouping | 039 | review |
