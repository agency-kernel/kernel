# Contract vnext

Frozen by the merge queue from v212 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Added (ADR 045, the push simulator and a device the provider gave up), nothing removed or changed:

- Reason `push.device_gone` (409): the push provider no longer knows the device; its row settles `refused` and the device is deleted.
- Reason `messaging.address_missing` (422): an adapter got a message with no address for a channel that needs one.

## Who must follow

Nobody has to change. Both reasons are read on a delivery row (its failure), never answered by a route the app calls.
