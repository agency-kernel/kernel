# Contract vnext

- **Status:** written by `tools/contract/bump.py` as `contracts/vnext/` on branch `feat/media-item` (back office
  D11, lane KD2b), from main's v36; the merge queue numbers it and freezes it when the branch lands. Migration
  `NEXT_media_items.sql`, numbered the same way.
- **Frozen at landing:** `surface.txt` changes; `http.json` and `http-modules.json` are main's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one entity, one reason code and one core field format; nothing removed or narrowed.

- The tutoring pack gains `media_item` (D11) on the generic records edge: `kind` (background, video), `name`, `url`
  (an https address or a pack asset `asset:<path>`; nothing is uploaded), `mode` (in_person, remote; none: both),
  `roles` (multi: the roles whose pages show it; none: every role), `sort_order`, and an active → archived lifecycle
  (`archive`, `reactivate`). The kind is fixed at creation.
- Core field format `https_or_asset` (`manifest::FORMATS`, served to clients as the field's `format_pattern`): an
  https address (lowercase DNS name whose last label starts with a letter: no IP literal (hex forms included), bare `localhost`, port, user
  info or trailing dot; no `@`, quote, parenthesis, backslash or whitespace anywhere) or `asset:` and a relative path
  of `[a-z0-9_-]` names joined by single dots and slashes (no `..`, no leading `/`, no scheme or host). Anything
  else on `url` answers `field.bad_format` (422, `{field: url, format: https_or_asset}`).
- Reason: `media_item.url` (422): a `*.localhost` host.
- The kernel never fetches the address. The UI loads it only as an image, a video or a CSS background, never in a
  frame (no video-host embeds without an allow-list).
- Access: every member of the agency reads media items (none is private: `mode` and `roles` narrow which pages show
  one, they are not access); only managers create, change and archive them.

## Who must follow

- HTTP clients and the UI: check `url` against the field's `format_pattern` before sending; show the new reason;
  resolve `asset:<path>` against the pack's assets; show an item only
  on the pages its `mode` and `roles` name.
