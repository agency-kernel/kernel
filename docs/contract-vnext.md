# Contract vnext

Frozen by the merge queue from v138 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- An effect of a derived state (`on_enter`) may name a setting in `states_key`: a `text_list` key whose list says in
  which of the effect's `states` it runs. The pack refuses to load when the key is unknown or cannot list a state.

## Who must follow

A pack that declares none of these keys loads and answers as before. No route changes shape.
