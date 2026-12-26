# Contract vnext

Frozen by the merge queue from v230 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `POST /v1/matching/counterparts` takes an optional `of`: a party of the other side (the provider whose slot it
  is, when the beneficiary side is searched). With it, only the people found who pair with that party under the
  matcher's compatibility rules come back (ADR 022 amendment 4, row k-match-compatibility). Without it the answer
  is unchanged. An `of` that is not a uuid is `field.wrong_type {field: of}` (422).
- One reason, 409: `matching.of_needs_one_other_side`, for an `of` on a matcher whose searched side has not
  exactly one other side.

## Who must follow

Nobody: `of` is optional and the answer without it is the same. A client that searches pupils for one provider's
slot (the matching page's other perspective) passes `of` to get only the pupils that provider may take.
