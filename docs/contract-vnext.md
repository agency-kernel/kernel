# Contract vnext

Frozen by the merge queue from v231 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A command's `requires_when` rule may name a setting in `fields_key`: of the rule's `fields`, only those the setting
  lists are required. The answer to a missing one is unchanged (`command.field_required`).
- A command may declare `given_by: { <field>: <other field> }`: a value in the other field answers for the required one.
  `manifest::CommandDecl` gains `given_by`; the report's hand-in uses it, with the same answers as before.

## Who must follow

A pack that declares none of these keys loads and answers as before. No route changes shape.
