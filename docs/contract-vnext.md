# Contract vnext

Frozen by the merge queue from v72 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `RelationDecl.through` and `RelationThrough` (G78): a relation may hop through a list on another entity
  (`entity`, `by`, `list`, `reverse`, `where`): forward, to the records whose `to` is one of the list's ids;
  reverse, to the owners of the lists that hold this record. Read with the caller's rights only: a hop row the
  writer cannot see refuses. Record rules may read `before` (the stored record). A relation to many into a
  module's entity now loads on an always-on entity and reads an empty list for a tenant with that module off.
  Additive: a relation without `through` behaves as before.
- New reasons `individual.archive_open_pair` and `individual.reactivate_without_guardian` (409, core reasons).

## Who must follow

- Packs: nothing to change. A rule that guards a state change against linked records declares a relation, with
  `through` when the link is a list on another entity (a guardian's children).
- Clients: an archive or reactivation of a person may answer one of the two new reasons; show its message.
