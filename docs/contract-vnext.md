# Contract vnext

Frozen by the merge queue from v264 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint declares `erase: { of, stays }` (ADR 048): for each way a record belongs to a person, what goes when they
  are erased, and every other field as staying. A blueprint without it, or with a field it says nothing about, does not
  load: `erase: nobody decided about <fields>`. Only the id, the version and the lifecycle state need no word, and an
  entity whose every way is `delete: true` lists nothing. A `ref` to a person's record that no `by` names is refused.
- `manifest::erase` holds the types. Nothing is erased yet: the request and the work come with later parts.

## Who must follow

Every pack author, external packs included: add the block to each blueprint, and add each new field to it.
`packs/README.md` explains it, `contracts/starter/` has one per kind of record. Clients: nobody.
