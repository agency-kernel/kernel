# Contract vnext

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

`manifest::AccessDecl` gains `guardian_view: Option<SelfView>` (f-guardian-child): a blueprint's `access.guardian_view { by, fields }`, the internal fields a guardian reads of their own children's records, under the new kernel action `view_guardian`. The field is optional, so every existing blueprint loads unchanged.

## Who must follow

Nobody has to. A pack that wants guardians to read some internal fields declares `guardian_view` and grants `view_guardian` in its guardian policies, and the Cedar schema regenerates with the new action. Clients see the same record shape, with more fields filled for a guardian.
