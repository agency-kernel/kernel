# Contract vnext

Frozen by the merge queue from v155 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: `POST /v1/occurrences/{id}/participants` is accepted while the session is planned, under way or over, takes
  `scope` (`this`, `following`) and answers `sessions` too. New reason `occurrence.report_validated` (409), new key
  `occurrence.provider_adds_people`.

## Who must follow

Nobody: a request without `scope` works as before.
