# Contract vnext

Frozen by the merge queue from v270 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A guardian uses a family code (f-family-code, part 2b). `POST /v1/family-codes/use` with `{ "membership_id", "code" }`
  answers `{ "child" }`: the code's person is listed in that guardian membership of the caller. Refusals: 403
  `identity.not_guardian`, 422 `identity.code_invalid`, 429 `identity.code_limit` (tries are counted per caller, over
  all their guardian memberships), 503 `identity.family_codes_off`. New config (int, ceiling):
  `identity.family_code_tries_per_hour` (default 5).

## Who must follow

Nobody has to. The family entry screen posts the code with the guardian's membership. A staff screen that offers
"family code" shows the refusal's text where the platform has none set up.
