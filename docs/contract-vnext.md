# Contract vnext

Frozen by the merge queue from v210 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A list's related sets (G-PCW-18): a blueprint's `list.related` declares sets of child rows (`RelatedDecl`: `name`,
`entity`, `by`, optional `on`, a fixed `where`, and the child `fields` a filter may name), surfaced as
`ListDecl.related`. A filter term `{ field: <set>, op: exists, where: <filter on the set's fields> }` keeps the rows with
at least one child row the reader may view (and, with the module of the child entity off, none). The meta's
`list.operators` names each set with `["exists"]` while its module is on. New reason `filter.nested_exists` (422): an
`exists` inside another. A saved view keeps an `exists` term whole or drops it whole.

## Who must follow

Nobody: an addition only. A client that does not send `exists` is unaffected, and no existing filter changes.
