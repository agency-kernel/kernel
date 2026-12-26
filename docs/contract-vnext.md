# Contract vnext

Frozen by the merge queue from v208 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: a session, a series, an extension or an edit that plans a session outside its tutor's commitment dates is refused
  (`occurrence.outside_commitment`, 409, `day`). New key `occurrence.within_commitment` (on by default).

## Who must follow

Nobody: new refusals, routes and keys; a blueprint that declares none of the new keys loads and checks as before.
