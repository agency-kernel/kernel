# Contract vnext: a publish checks the values of an agency's filters and times them (k-filter-config)

Frozen by the merge queue from v300 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## The filters an agency chooses for a page

- `/v1/screen-overlays` answers also `slow_filters`: the filters just published that were slow on the agency's own data.
- New refusals of a publish: `ui.overlay.filter_value` and `ui.overlay.filter_slow` (422).
- Follows: nobody.
