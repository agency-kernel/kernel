# Contract vnext

Frozen by the merge queue from v253 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Family codes are kept under the deployment's key (f-family-code, part 2a). `POST /v1/records/{entity}/{id}/family-code`
  answers 503 `identity.family_codes_off` where the deployment sets no `AP_FAMILY_CODE_KEY`. Nothing else changes.

## Who must follow

Nobody has to. A staff screen that offers "family code" shows the refusal's text where the platform has none set up.
