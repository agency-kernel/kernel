# Contract vnext

Frozen by the merge queue from v91 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A message step can reach several people (k-notify-recipients, part 1 of 5).

- `Notify.to` is optional and `Notify.recipients` is new, a list of `RecipientSet` (`field`, `guardians_of`): a step gives exactly one of the two. A step that says `to` reads, sends and fingerprints
  as before, so no automation version changes.
- Config, for a tenant to set: `messaging.recipients_max` (default 200, 1 to 2000).
- Reason `messaging.too_many_recipients` (409, `max`): the step reaches nobody and its job is a dead letter.

## Who must follow

- Code that reads `Notify.to` reads an option now (the occurrences module does). No pack has to change.
