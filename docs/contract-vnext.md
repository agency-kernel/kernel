# Contract vnext

Frozen by the merge queue from v52 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Two new reasons, both 422: `ref_item.link_kind` (a reference item's new `link_id` names an item of a kind its own
kind does not declare: an activity links only to an activity type, other kinds take no link) and
`ref_item.link_archived` (the link names an archived item). `ref_item` gains the optional `link_id` and its read-model
label `link_label`.

## Who must follow

Clients that write reference items: show the reasons' text when they come back. Readers of reference items may
show `link_label`. Nothing else changes; no existing item has a link.
