# Contract vnext

Frozen by the merge queue from v328 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `Blueprint` gets an optional `open: Option<SignupOpenDecl>` (f-self-signup): what a sign-up request of a type the
  agency opens at once creates (the declared principal it runs as, the requester's record and how the request fills
  it, each type's membership role and fixed values). A blueprint without it loads as before.

## Who must follow

Nobody: the field is optional and defaults to none. Code that builds a `Blueprint` literal adds `open: None`.
