# Findings: kmsg/failed-messages

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 3 (f-message-texts), the failed sends.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-failed-1 | A message that could not be sent was visible in the database only; a list of all failures would show a site's staff the sessions of another site | Staff read failed messages through their right to see the settings and, per row, their own view of its record | server `failed_messages` staff_read_the_failures_of_records_they_see, the_list_is_capped_and_its_scan_bounded; mutations kmsg-failed-settings-view, -under-view, -cap, -scan | 004 | enforced |
| kmsg-failed-2 | A provider's refusal can quote the address it was given | Of a reason, the list shows the code and named parameters only | server `failed_messages` a_failure_shows_its_reason_without_the_address; mutation kmsg-failed-reason-shown | 006 | enforced |
