# Contract vnext

Frozen by the merge queue (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Each kind of `GET /v1/settings/connections` has `confirm`: what an admin must say yes to before a provider is used
  (`provider`, `setting`, `texts` by language). `PUT` without that setting `true` answers 422
  `connection.not_confirmed`, unless `off` is `true`. No provider on offer asks for one yet.

## Who must follow

Nobody has to.
