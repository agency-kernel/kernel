# Contract vnext

Frozen by the merge queue from v122 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A message step can say who gets the replies (k-notify-recipients, part 5 of 5).

- `Notify.reply_to` (one person: `field` or `through`) and `Message.reply_to`. Both optional.

## Who must follow

- No pack has to change.
- A channel adapter that can carry a reply address sets it from `Message.reply_to`; one that cannot ignores it.
