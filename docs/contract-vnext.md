# Contract vnext

Frozen by the merge queue from v277 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `PUT /v1/config/theme/pictures` is new (edit on Settings): the file itself as the body, PNG, JPEG or WebP; answers
  `{sha256, type, size}`. Uploading shows nothing. `GET /v1/config/theme/pictures/{sha256}` (view on Settings) gives it
  back.
- New setting `brand.pictures`: which picture is the logo, the tab icon and the others, each by its `sha256`; once
  published, `GET /v1/config/theme` has it as `pictures`, and the app's `brand.json` names those pictures, before
  sign-in too.
- New settings of the platform: `brand.picture_max_bytes`, `brand.unused_picture_days`. New reason
  `brand.picture_unknown {picture}` (422).

## Who must follow

- The console's Theme page, for the upload.
