# Contract vnext

Frozen by the merge queue from v77 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Four declared refusal codes for a tenant's screen overlay document (ADR 030), all 422: `ui.overlay.format`
  (`path`), `ui.overlay.too_large` (`max`), `ui.overlay.unknown_label` (`lang`, `key`) and `ui.overlay.label_length`
  (`lang`, `key`, `max`).
- Four kernel routes on the `Settings` resource: `GET /v1/screen-overlays` and `GET /v1/screen-overlays/{route}`
  (`view`), `PUT /v1/screen-overlays/draft` and `POST /v1/screen-overlays/publish` (`edit`, a tenant-wide admin).
- Three more refusal codes, 422: `ui.overlay.unknown_id` (`path`), `ui.overlay.root_hidden` (`page`) and
  `ui.overlay.required_hidden` (`page`, `node`, `field`); the document gains `nodes` (hidden, hide_fields,
  field_order, child_order per page node) and `menu` (order, hidden), with the declared limit
  `screens.overlay_max_nodes`.
- `GET /v1/screens/{entity}?route=&locale=&programme=&mode=&platform=&kind=` (generic, `view` on the entity): the
  page the caller gets, Cedar-hidden internal fields removed, then the tenant's live overlay applied (it only drops
  and reorders). The admin read `GET /v1/screen-overlays` gains `roles`, `platforms` and `menu`; the screen read
  gains `elements` and a `preview` for `?roles=&platform=` (field names and labels only, never record values).
- `/v1/meta` labels: a label the tenant published an override for answers the tenant's text (plain text, never
  evaluated) in the asked language before the pack's; nothing changes for a tenant without overrides.

## Who must follow

Nobody. Clients that list refusal codes may add the four labels (`reason.ui.overlay.*`, en and fr in the core pack).
