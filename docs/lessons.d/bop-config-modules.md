# Findings: bo-config-modules

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| bop-modules-1 | The effective list of paused automations holds the platform's and the agency's together; a page that edits it would write the platform's back as the agency's own | A page that edits an additive list reads each level on its own, never the sum | server `config_modules` each_agency_reads_its_modules_and_automations; mutation bop-config-modules-platforms-holds-apart | 029 | enforced |
| bop-modules-2 | A pack keeps an automation's older versions declared until their jobs have run, so the declared list repeats it | What people read lists an automation once, in its newest version | the same test and an_automation_shows_its_newest_version_and_the_packs_mode; mutations bop-config-modules-newest-version-only, bop-config-modules-newest-not-oldest | 029 | enforced |
