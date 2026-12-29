# Findings: kgap/file-keep-setting

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row f-files (the delete-after period as a declared setting,
ADR 031 decision 7).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-file-keep-1 | A file waiting for a decision was deleted after a fixed 7 days written in the automation. A setting could give a delay, but only in minutes: any key was read as minutes whatever unit it declared, so a key in days would have deleted the file within the hour. | A `relative_time` offset `after` or `before` a key counts in the key's declared unit: minutes, or calendar days in the agency's zone. A key with no unit, or one in seconds, is refused at load. | `a_delay_setting_and_its_fixed_values_are_checked_at_load`, `an_agency_keeps_a_waiting_document_shorter_never_longer`; mutations `kgap-file-keep-days`, `kgap-file-keep-unit-checked` | 031 | enforced |
| kgap-file-keep-2 | How long a file is kept bounds what an agency holds about a person: it may shorten it, never lengthen it. A `max` alone refuses a write above it, but an agency could still go above a lower platform value, and a value stored earlier above the max was read as it was (pre-review). | A retention or limit key an agency may only shorten declares `ceiling: true` with its `max`: a write above the max is refused, and every read holds the agency's value to the platform's. A change replans the files waiting under the current version. | `an_agency_keeps_a_waiting_document_shorter_never_longer`, `no_agency_keeps_a_document_past_the_platform_s_period`; mutations `kgap-file-keep-max`, `kgap-file-keep-ceiling` | 031 | enforced |
