# Contract vnext

Frozen by the merge queue from v78 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Two new reasons, both 422: `proposal.site_required` and `engagement.site_required`, an in-person proposal or pair
without a site. `site_id` of a proposal and of a pair may now be null when `delivery_mode` is `remote` (the matching
request may leave it out: the `site_id` input of `POST /v1/matching/proposals` is no longer required).

## Who must follow

Clients that read a pair's or a proposal's `site_id` or `site_label`: both may be null for a remote one. Clients
that create pairs show the new reasons like any record rule refusal.
