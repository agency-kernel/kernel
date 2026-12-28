# Contract vnext

Frozen by the merge queue from v293 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `kernel_api::calendar` is new (ADR 049): `CalendarEntry` and the port `Calendar` (`stamp`, `put`, `remove`).
- `manifest::Manifest.calendar` is new: the pack's `calendar.yaml`, or none.
- Reason codes `calendar_sync.not_connected`, `.connect_again`, `.refused`, `.unavailable`.
- Settings `calendar_sync.shows` (confirmed by name) and `calendar_sync.simulator_key` (a secret).
- The connection kind `calendar` has `recipients: false`: while it is tested nothing is written at all.

## Who must follow

Nobody has to change anything. A pack without `calendar.yaml` has no calendar sync. An adapter of a calendar provider
implements `adapter_calendar::Service`.
