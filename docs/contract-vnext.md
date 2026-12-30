# Contract vnext

Frozen by the merge queue from v340 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

`Notify` gains an optional `honours` (new type `Honours { entity, party, field }`): a message step leaves out whoever turned
it off in their own settings record (f-support-notifs, G35; docs/messaging.md). Additive: a pack without it loads and
sends as before.

## Who must follow

Nobody has to change. A pack may declare `honours` on an automation's message step; code that builds a `Notify` by
hand adds `honours: None`.
