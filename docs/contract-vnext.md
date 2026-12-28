# Contract vnext

Frozen by the merge queue from v300 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: a session carries `provider_alert` and `pupil_alert`, `missing` while that person has not joined a remote tutorial
  under way past the agency's delay, else empty; and `cancel_counted_at`, when it was cancelled, empty for the closed reason `site_closed` and for one the planner cancels past a commitment that got shorter.
- Settings: `occurrence.pupil_late_minutes` (5), `occurrence.missing_alerts` (`pupil`, `provider`: who is reported),
  `occurrence.cancel_alert_count` (3; 0 never tells), `occurrence.cancel_alert_days` (30) and
  `occurrence.cancel_alert_ignores` (`site_closed`: the codes of the agency's own reasons that are not counted).
- Messages: `message.occurrence.pupil_missing`, `join_now`, `pupil_missing_staff`, `provider_missing_staff`,
  `cancelled_often` and `cancelled_often_staff`, each with its own switch.
- Manifest: an automation may be `repeated`: its run goes on once those like its record, over a period, are a count or more,
  and at most once in that period (`automation.count_not_reached` otherwise). A mark and a timer may be `listed`: only while a list
  setting holds a value, and a mark's rule may say while what it `stays`.

## Who must follow

A screen of a remote session may show the banner of who is missing from the two fields instead of the times. An agency that
wants none of these messages empties `occurrence.missing_alerts` and sets `occurrence.cancel_alert_count` to 0. Emptying
the list for `provider` also stops the existing message that says the tutor is late, for sessions on site too.
