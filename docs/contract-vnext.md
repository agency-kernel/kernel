# Contract vnext

Frozen by the merge queue (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Refusal codes, answered only by the platform operator routes under `/v1/platform/` (ADR 029):

- `platform.unknown_tenant` (404): the operator named a tenant this platform does not have.
- `platform.tenant_exists` (409): a new tenant has the name of an existing one (letter case ignored).

One tenant route is added: `GET /v1/audit`, the audit log of the caller's own tenant, for its tenant-wide admins. It
answers `{"items": [...], "next": ...}`, newest first; `next` goes back as `before`, and an empty page is the end.

`PATCH /v1/settings` accepts one more, optional body key: `reason`, a text for the audit log (blank text is
`field.missing`). Without it the log holds a reason the server wrote, which names the changed keys and is marked
`reason_generated`.

No existing code, type, trait or HTTP envelope changed.

## Who must follow

Nobody has to change anything. A settings client should start to send `reason`. A client of the platform routes shows the
codes with the core pack's translations (English and French). Clients of the tenant routes never receive them.
