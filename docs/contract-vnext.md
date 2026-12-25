# Contract vnext

Frozen by the merge queue from v127 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Route `GET /v1/popups/now`, checked on the Cedar entity `Popup` (`owner`: the caller), as `Inbox`.
- Config keys `popups.enabled` and `popups.banner_max`; a tenant table `popup_marks`.

## Who must follow

Nobody has to: a pack without `popups.yaml` behaves as before.

A pack that wants popups grants `view` and `edit` on `Popup` where `resource.owner == principal` (the tutoring pack
shows how); without the grant nobody is shown one. Clients that draw popups ask at sign-in, on a page and after a
command, and name in `seen` what they closed at that moment.
