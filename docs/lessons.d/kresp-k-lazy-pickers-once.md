# Findings: kresp/k-lazy-pickers-once

Same columns as [lessons.md](../lessons.md). Lane K-RESP, gap G-PCC-LAZY-PICKERS (found by a pack lane).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-lazy-pickers-once-1 | The UI compiler counted every picker (and command input) as its own on-demand query, so a page whose forms pick from the same few lists reached the lazy query budget (6 of 6) and no further option-list field fitted, though the reader searches each list once | A page's lazy query budget counts a query that several pickers or inputs name once, as a drawer form's sources already were; two different queries still count two, the limit itself is unchanged, and a picker on a page-level form stays in the lazy budget | unit lazy-pickers-once.test.ts (one query, two queries, two forms, an input with a picker, page-level form); validator and person-picker tests refuse seven different queries; mutations kresp-lazy-picker-* | - | enforced |
