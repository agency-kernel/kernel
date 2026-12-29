# Contract vnext

Frozen by the merge queue from v322 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A new refusal, `availability.site_missing` (422): a person's availability window names a site. A programme's window
  may now name none (it runs for the whole agency).
- Read model: a label may copy a json field of its target when it is a multi-select with options, read by an access
  attribute of kind `list` (ADR 004). The tutoring pack's `availability` copies its programme's `roles` this way
  (`programme_roles`).

## Who must follow

Clients that create a person's window already send a site; the new code names the case. A programme window's
`site_id` may be null. No route changed shape.
