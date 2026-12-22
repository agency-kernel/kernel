# Findings: kgap/count-override

Same columns as [lessons.md](../lessons.md). Lane K-GAP, ORCH #62 (a demo run's CSV import step).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-count-override-1 | G-PCL-7 gave core count texts a singular (`<key>.one`). A tenant that overrides `import.read` with "{n} ligne(s) lue(s)." and no singular then read the core's "1 ligne lue." for one row, and a demo step waiting for its own text failed | A layer of strings that sets a count text without its singular drops the singular underneath: the layer's wording holds for every count unless it sets `<key>.one` itself | unit plurals.test.ts "a tenant's count text without its singular stays the tenant's"; mutation kgap-strings-count-override-keeps-tenant-wording | 012 | enforced |
