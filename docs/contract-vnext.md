# Contract vnext

Frozen by the merge queue from v253 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Fields a tenant adds: metadata and export

- `/v1/meta/{entity}` gains `own_fields`: the fields the caller may read through one of their roles, whether or not a
  record is there, each with `name` (`x.<code>`), `code`, `type`, `label` (in `?locale=`), `required`, `rules` and,
  for a choice, `choices`: the `entity` that holds the choices, and its field `by` that must equal `list`. `options`
  are those choices as the caller sees them (`value`, `label`, and `retired`: still held by records, never taken
  anew). Empty when there is none.
- `/v1/records/{entity}/export.csv`: without `fields`, the tenant's fields the caller reads follow the pack's; `fields`
  takes `x.<code>`. A choice is written by its label, several joined by `; `. Takes `locale`, for the labels of the
  tenant's fields and choices.
- A list, its count and its export filter by `x.<code>` (`f.x.<code>=` or a term of `filter`) with the `operators` its
  entry of `own_fields` names. A field the caller reads nowhere is refused as `list.not_filterable`, like one that
  does not exist. Sorting, grouping, saved views and an agency's own measures do not take them yet.
- `/v1/usage/option_value/{id}` also counts the records that hold the choice in a tenant's field.
- Follows: nobody; each is new, or optional.
