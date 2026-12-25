# Contract vnext

Frozen by the merge queue from v155 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `GET /v1/records/{entity}/export.csv` takes in `fields` the computed columns a list shows as well as the entity's
  fields (labels, computed values, counts, lookups, list labels, ratios, ages); before, one of them answered
  `field.unknown`. A list of names is written as the names the reader sees, separated by commas. Without `fields` the
  file holds the entity's fields, as before.
- The same route takes `locale`: the headers and the option labels come in that language, with the agency's own
  labels first. Without it they are in English, as before, but now with the agency's own labels.
- `manifest`: `Blueprint::read_labels`, the computed columns each with its label's key.

## Who must follow

Nobody has to. A client that exports a list may ask for every column it shows and send the reader's `locale`.
