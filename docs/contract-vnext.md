# Contract vnext

Frozen by the merge queue from v306 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

`TimerHandler::run` gets a unit of work that is `Records + Settings`, where it was `Records`: a handler reads its settings in the transaction of its job, and needs no kernel of its own. `InboundHandler::run` gets the same. HTTP, reason codes and the database are unchanged.

## Who must follow

Whoever writes a timer or inbound handler: add `+ Settings` to the bound of `run`, and read settings through `unit`. A handler that keeps a kernel to read settings opens a second connection while its job holds records locked, which can wait for ever.
