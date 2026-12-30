# Findings: kid/notif-honours (f-support-notifs part 1b: the tutoring reminders honour each member's own settings)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kid-nh-2 | A new version of six automations copies each block, so 17 mutations of the old versions no longer had a unique search text and the commit hook refused the change | A mutation of an automation targets its current version: when a version is added, its mutations are moved to it (search widened backwards from the new copy until unique) and run again | `scripts/mutate.sh --check` (the commit hook); the 17 retargeted entries run, all caught | - | done |
| kid-nh-4 | The setting (G35) is only worth something where the pack declares it: a reminder that forgets `honours` still tells everyone | The pack test names every reminder whose current version must honour a choice, and which | `the_reminders_honour_each_persons_settings`; mutation `kid-notif-honours-shipped` | messaging.md | done |
