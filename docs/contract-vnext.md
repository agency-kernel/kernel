# Contract vnext

Frozen by the merge queue from v44 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Manifest `CountDecl` (a blueprint's `read_model.counts` entry) gains an optional `through: { entity, by, list }`
(new type `CountThrough`, G24): a count through a uuid list on another entity, each distinct `by` counted once, both
reads under the caller's own view. Existing blueprints load unchanged (the field defaults to absent).

## Who must follow

Nobody needs to change anything: the field is optional and additive. Code that builds a `CountDecl` by struct
literal adds `through: None`.
