# Contract vnext

Frozen by the merge queue from v151 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `Notify.settings` (text variable to a `text` key with a `format`) and the reason `messaging.setting_empty` (422; `key`,
  `template`).

## Who must follow

- No pack has to change. Code that builds a `Notify` sets `settings`.
