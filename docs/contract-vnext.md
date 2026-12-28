# Contract vnext

Numbered by the merge queue when the branch lands. Changed: `surface.txt`.

## What changed

- `site_profile.partner_at`: a site that was a partner before it was kept has none; if it leaves and comes back, it is
  dated from its return.
- A membership is refused with 409 `site_profile.not_open` while the site's prospection stage is not open to its role. The
  setting `site.assign_steps` (a list of `role:stage`) says which are; a role it does not name is never held back. A
  coordinator's `scope` is held to it as their seat is; a scope over a wider unit is not. A site without a profile is
  open, so a profile made for a site already running starts at `none` and holds new people back until its stage is set.

## Who must follow

A screen that adds a member shows the new refusal, and a new site becomes a partner before its people come. The rest is
optional.
