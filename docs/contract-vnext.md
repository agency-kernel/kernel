# Contract vnext

Frozen by the merge queue from v102 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint may declare `shorten`: text fields stored short as the tenant's settings say. Each entry names the
  `field`, the fields shown `with` it, the records it applies to (`when`), the field whose value decides (`by`), three
  config keys (`values`, `letters`, `mixed`) and the reason of a write that leaves `by` empty (`refused`). The loader
  checks it; no blueprint declares one and no write reads it yet.

## Who must follow

Nobody: every pack loads as before.
