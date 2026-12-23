# Contract vnext

Frozen by the merge queue from v119 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Sign-up codes, kernel half (f-self-signup): new refusals 422 `identity.code_address_invalid` (not an email address
  or a `+` phone number of 8 to 15 digits), 422 `identity.code_invalid` (wrong, used, expired, past its tries or
  another sign-in's: one answer), 429 `identity.code_limit` (too many codes to the address this hour). New config
  `identity.code_ttl_seconds`, `identity.code_attempts_max`, `identity.code_sends_per_hour`.

## Who must follow

Nobody: new refusals and config keys only; nothing existing changes.
