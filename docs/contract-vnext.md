# Contract vnext

Frozen by the merge queue from v172 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Usage

- New routes `GET /v1/usage/{entity}/{id}` (where a record is used as a value) and `GET /v1/usage/{entity}?field=`
  (where a field is used): `fields[]` with `entity`, `field`, `records` (null when the field is hidden from the
  caller) and `uses[]` (`by`, `name`), and `views`, a count of saved views. For editors only.
- Follows: nobody, the routes are new.
