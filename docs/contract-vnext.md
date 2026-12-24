# Contract vnext

Frozen by the merge queue from v130 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/help?locale=` (ADR 030 decision 12; Cedar `view` on the new kernel entity `Help`, which every member of
  the tenant has and no system principal has): `{ "link": "<https url or empty>", "phone": "<number or empty>",
  "texts": { "<audience>": "<text>" } }`. `texts` holds the live help text of each audience the caller holds as a
  role, in `locale`, with the tenant's wording applied. An empty `link` or `phone` is not set.
- `GET /v1/screen-overlays` answers `help`: for each audience with a help text, `{ audience, key, names, pack }`
  (its name `target.audience.<audience>` and the pack's text per language), for the console's Help page.
- New config keys `help.link` and `help.phone` (text; platform, pack and tenant scopes; console group `help`).
- `KeyDecl` gains `format`: a core format name (`manifest::FORMATS`) a `text` key's value must match. The empty text
  always fits. A value that does not match is refused like any value outside its key's type (422).
- Two core formats join `email` and `https_or_asset`: `https` (the `https://` half of `https_or_asset`) and `phone`
  (an optional `+`, then 4 to 24 digits, spaces, dots or dashes, starting and ending with a digit). Field rules may
  use them too.
- Pack labels `help.text.<audience>` (tutoring: one per audience value); a suffix that names no declared audience is
  refused at load.

## Who must follow

- Apps that show a help panel read `GET /v1/help` once the person is signed in, and show the link, the phone and the
  texts it answers. Nothing else changes for existing calls.
- Clients that check field formats with their own copy of the format list add `https` and `phone`.
