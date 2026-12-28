# Contract vnext

Frozen by the merge queue from v277 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/config/theme` is new (view on Settings): `pack` (the pack's look: `set`, `schemes`, `sizes`), `colours` (the
  tokens an agency may change), `overlay` (its own values, per scheme too) and the settings' `version`.
- New setting `brand.palette` (type `palette`, tenant scope): `{"set": {token: "#rrggbb"}, "schemes": {...}}`, written
  through the settings and their drafts.
- New reasons, all 422: `theme.colour_unknown {colour}`, `theme.scheme_unknown {scheme}`, `theme.not_a_colour {colour}`,
  `theme.contrast_low {scheme, text, ground, ratio}`.
- Left out of v276's notes: `GET /v1/config/modules` (view on Settings) is new there, the modules and automations of the
  pack and what the platform, the pack and the agency each set on them.

## Who must follow

- The console's Theme page, when it is wired: the agency's colours are one setting, so one draft, not one per token.
