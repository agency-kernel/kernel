# Lessons of boui/console-tick

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-64 | The audit found ten console items built (scr-console-tick); three had no test that could fail: reordering media items, a manager reading the settings, the activity lists' export by role and agency. One (RULE-SES-036) was not built at all: the two signup reminders are bounded each, never against each other | An item is marked covered only with a test that goes red when the rule goes; each of the three now has one. The reminder order stays open in the row | media_items.rs `a_manager_reorders_media_items_and_every_list_follows`, settings.rs `a_manager_reads_the_agencys_settings`, reference_data.rs `each_role_exports_the_activity_lists_and_another_agency_none_of_them`; mutations `boui-tick-*` |  | done |
