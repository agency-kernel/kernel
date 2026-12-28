# Contract vnext

Frozen by the merge queue from v290 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A command may declare `not_again` (`since`, `within_key`, `refused`): refused (409) on a record it ran on within the
  minutes the setting gives, and its `_can` flag is false until then.
- `report_section.reminded_lately` (409); a report section gains `reminded_at`.

## Who must follow

A pack that declares none of these keys loads and answers as before. No route changes shape.
