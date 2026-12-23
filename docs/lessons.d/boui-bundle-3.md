# Findings: boui/bundle-3

Same columns as [lessons.md](../lessons.md). Small console items while the lane's rows wait on endpoints.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-21 | The versions endpoint landed with another path and shape than the fixture had planned (`/v1/settings/versions`, overlays, a user id, no change count, no planned publish) | When an endpoint lands, the fixture takes its real shape and one adapter maps it to what the pages read; what the server cannot say (a planned publish, a name) leaves the page | publish.spec.ts "the history reads the server's versions", "product build: the history comes from GET /v1/settings/versions" | | done |
| boui-22 | I called two numbers "always equal" and left a surviving mutant on that claim: the answer's `version` is the settings version, which a direct change moves without adding a published version (review #68); home then said nothing was published | A surviving mutant is equivalent only once a test or the contract shows it; otherwise it is a missing test. Read the endpoint's contract before mapping its numbers | overview.spec.ts and publish.spec.ts "product build: after a direct change …" | | done |
