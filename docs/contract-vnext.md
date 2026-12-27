# Contract vnext

Frozen by the merge queue from v281 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/me/landing` is new (k-landing-by-state). It answers the signed-in member `{state, page}`, under their own
  `Prefs` view:
  - `state` is their own onboarding dossier status (ADR 032), or `member` when they have none;
  - `page` is the first `role:state=page` pair of the new key `identity.landing_by_state` that matches one of their
    roles (`*` for any) and that state. With no matching pair it is null.

## Who must follow

The apps may read it at start and open `page` instead of their own landing page; part 2 of the row does that. No
existing request or answer changes shape.
