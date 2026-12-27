# Contract vnext

Frozen by the merge queue from v292 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## The filters an agency chooses for a page

- `screen-overlays/1` gains `filters` (optional); a document without it is unchanged. New key `filters.per_block_max`;
  new refusals `ui.overlay.filter_field`, `filter_look`, `filter_operator`, `filter_parent` and `too_many_filters` (422).
  There the `filter.*` refusals carry `path` too.
- Follows: nobody.
