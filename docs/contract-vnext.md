# Contract vnext

Frozen by the merge queue from v277 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- The app's theme files under `/app` and `/app/native` (no sign-in) are drawn with the agency's published
  `brand.palette`: the same paths, other colours, no new build.
- New settings of the platform: `ui.look_cache_seconds`, `ui.look_wait_ms`.
- `GET /v1/config/theme`: `pack` also has `look` and `brand`. `colours` holds, over a pack that chooses a look, the
  colours that look mixes too (`color.brand.text`, `sheet.frame`, `panel.background`).

## Who must follow


- A build made before this one names no pack or no look (`theme/<name>/pack.json`): it is served as built until it is made again.
- The Theme page saves those three per scheme, never in `set`: `set` goes over the look's own dark values.
