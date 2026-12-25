# Contract vnext

Frozen by the merge queue from v172 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Route `POST /v1/popups/{id}/shown | close | snooze | done` (body `{ revision }`), checked on the Cedar entity `Popup`
  (`owner`: the caller), as `GET /v1/popups/now`.
- Reasons `popup.blocking`, `popup.snooze_not_allowed` and `popup.no_acknowledge` (409).

## Who must follow

Nobody has to: a pack without `popups.yaml` behaves as before. A pack that wants popups grants `edit` on `Popup` where
`resource.owner == principal`, beside its `view` (the tutoring pack does); without it nothing can be closed or put off.
