# Contract vnext

Frozen by the merge queue from v77 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Account type and terms (f-self-signup, owner 21 Dec): the request also takes `account_type` (`parent` | `tutor`),
  `track` (`remote` | `in_person`, required before a tutor's request is approved: 409 `command.field_required`) and
  `terms_version`, which must be the agency's current one (config `identity.terms_version`; new 409
  `identity.signup_terms_outdated`). The kernel stamps `terms_accepted_at`. An agency without a terms version takes no
  requests (403 `identity.not_member`).

## Who must follow

Nobody. The entity and the routes are new; nothing existing changes. A client that offers sign-up posts the first
route after the provider's sign-in and shows that the request waits; a coordinator's screen lists `signup` records and
posts the second.
