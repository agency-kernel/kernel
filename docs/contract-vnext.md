# Contract vnext

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Pack: entities `option_list` and `option_value` (`code` fixed once created, `label`, `labels` per language,
  `sort_order`, state active or archived). Every member of the agency reads them, managers write them. `ref_item` gains
  `labels`, and its `code` is no longer updatable.
- Manifest: `search.labels` of a source names a `languages` field of the target, shown and searched in the reader's
  language. The three `ref_item` choices of `individual` declare a source: an archived item is refused to a new record
  (`field.ref_not_found`) and kept on the ones that hold it.
- Follows: whoever changed `ref_item.code` by PATCH, an import or a console included, is refused
  (`field.not_updatable`): a wrong code needs a new item. Whoever sends an archived item as a new choice is refused.
