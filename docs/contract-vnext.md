# Contract vnext

Frozen by the merge queue from v135 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New route `POST /v1/diagnostics` (action `create` on the tenant's kernel entity `Diagnostics`, which every member
  holds). It takes one crash report or failed call from a member's app as a closed schema:
  - `kind`: `crash` or `call`;
  - `client`: `web` or `native`;
  - `app_version` and `platform`;
  - optionally the screen's `route`, as its pattern (`/people/{id}`), never its values: a route holding a record id
    or a number is refused;
  - for a call, its `call_code` (required) and `call_step`;
  - a `message` and optionally a `stack`.

  It answers `{ "kept": bool }`, which is `false` when diagnostics are off for the platform or the agency, or when
  the agency has sent `diagnostics.reports_per_day` in the last 24 hours (a client does not retry it). The kernel
  scrubs the message and the stack (emails, URL queries, quoted text, record ids and digit runs become `[x]`; control
  characters are dropped) and keeps no actor and no address. An unquoted name in an error's words is not found: a
  client should not put what a person typed into its message.
- New reason `diagnostics.invalid` (422, param `field`): a key outside the schema, or a value of the wrong shape.

## Who must follow

Nobody has to: the route is new and nothing calls it yet. The apps start sending reports in k-client-diagnostics
part 2.
