# Contract vnext

Frozen by the merge queue from v130 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A command may declare `form_rules` (ADR 033) on its inputs, with `inputs` readable in their conditions;
  `/v1/meta/{entity}` gains `form` on each command input, of the same shape as a field's.

## Who must follow

Nobody has to: the key is optional, and a command without `form_rules` behaves as before.

A client that asks a command's inputs itself: read `form` of each input as it reads a field's.
