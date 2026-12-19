# Findings: uifix/nav-icon-tabs

Same columns as [lessons.md](../lessons.md). G-PCL-2 (#187): a pack's phone tab bar draws icons only, with counts on
some icons (open items, unread messages), where the platform's tabs always drew their labels and had no count but the
header bell's.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-nit-1 | Tabs could not drop their labels, and no tab could show a count; a first draft of the web count was clipped by the tab's ellipsis rule (`:last-child` outranked the override) while a "visible" check still passed | Icon-only tabs keep each label as the tab's accessible name (and the count in it: "Reports, 7"); a nav badge's query is a reference the walk drops alone; a drawn count is checked by what the page hits at its edge, not by visibility | `spikes/s4-ui/test/unit/nav-badge.test.ts`; `spikes/s4-ui/test/e2e/nav-badges.spec.ts`; `tests/mutations.d/ui-nav-icon-tabs.yaml` | 012 | enforced |
