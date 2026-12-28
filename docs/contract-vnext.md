# Contract vnext

Frozen by the merge queue from v310 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A file field may be declared written once: `file: { ..., once: true }` (`FileDecl.once`, default false). Its first
  upload stays: `PUT` and `DELETE /v1/files/{entity}/{id}/{field}` on a field that holds its file answer 409
  `file.written_once` (params: `field`) to every caller. A `DELETE` of such a field is refused whatever it holds.
- New reason `file.written_once` (409).

## Who must follow

Nobody must: no pack field is written once yet (the signed copy of f-onboarding-docs-contract is the first). A
client that offers replace or delete on a file field may hide both when its field is `once`.
