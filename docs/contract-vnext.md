# Contract vnext

Frozen by the merge queue from v130 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/sign-up` answers `terms_url` beside `terms_version`: the address of the agency's terms text
  (`identity.terms_url`), `null` while the agency has published none (kmob #147). Then `POST /v1/sign-up` refuses every
  request with `identity.signup_terms_unpublished` (409, new): a consent is never taken to a text the person cannot
  read.
- New config key type `https_url` (`KeyType::HttpsUrl`): an absolute `https://` address with a host, or empty. New key
  `identity.terms_url` (tenant only, empty by default).

## Who must follow

An agency that takes sign-ups sets `identity.terms_url` beside its terms version, or it takes no request until it does.
Clients: nothing else changes. The app's sign-up screen (k-signup-screen part A) reads it.
