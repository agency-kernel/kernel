# Rich filters and saved views (branch `feat/rich-filters`)

Closes platform gap 2 of the learner back-office test (`spikes/bo-learners/FINDINGS.md`, RESULTS rows 5–6): lists
get a typed filter vocabulary compiled by the kernel, and saved views per user and per role. Everything is declared
by config: which fields filter comes from the blueprint `list` contract, which operators apply comes from the field's
type, limits come from declared keys (H11).

## Filter vocabulary (wire form)

A filter is JSON, sent as the `filter` query parameter of `GET /v1/records/<entity>`, `/count` and `/export.csv`
(URL-encoded). It is ANDed with `q` (free-text search) and the older `f.<field>=<value>` equality filters, which the
kernel turns into `eq` terms of the same filter (one compiler, so the same contract and reference rules apply).
`q` is read word by word (G-PCW-22): each word must match one of the list's search fields, in any order, so «Chloé
Laurent» and «Laurent Chloé» both find first name Chloé, last name Laurent. A search of more words than a filter's
terms (`records.filter_max_terms`) is refused with `filter.too_many_terms`. A `q` of several lines (`%0A`) holds one
search a line, and a record any of them finds is listed (RULE-LST-004, `search.chips` of `table@2`); the words of all
lines count together.

```json
{ "and": [
  { "field": "level", "op": "in", "values": ["primary", "middle"] },
  { "or": [ { "field": "group_id", "op": "eq", "value": "<uuid>" }, { "field": "group_id", "op": "is_empty" } ] },
  { "field": "created_at", "op": "relative", "span": "this_week" },
  { "field": "birth_date", "op": "range", "from": "2010-01-01", "to": "2012-01-01" },
  { "field": "last_name", "op": "contains", "value": "dup" }
] }
```

A node is a group (`{"and": [...]}` or `{"or": [...]}`, groups nest) or a term (`field`, `op`, operands). Unknown
keys are refused. A term's field must be in the blueprint's `list.filter` (or, for `contains`, in `list.search`).

| Field kind (from the blueprint) | Operators |
|---|---|
| closed list (`rules.options`) or the lifecycle field (values must be declared options or states) | `eq`, `in`, `not_in` |
| reference (`ref:`), uuid | `eq`, `in`, `not_in` |
| other text | `eq`, `in`, `not_in`, `starts_with` (the value begins with `value`, case ignored: a postcode's department); `contains` when the field is in `list.search` (a text lookup may be: it matches the name the reader sees) |
| int | `eq`, `range` |
| decimal | `eq`, `range` (values as decimal text or an integer, compared as numbers) |
| date, timestamp | `range`, `relative` |
| bool | `eq` |
| multi-select (a json list of declared `options`, `multiple: true`) | `contains_any` (`values`: the row's list holds at least one, each a declared option) |
| list of references (a json field with `ref: <entity>` and `rules: { multiple: true }`, optionally `ref_where: { <text field>: <value> }`) | `contains_any` (`values`: ids; only items the reader can see match) |
| any nullable field | `is_empty`, `is_not_empty` (a list with nothing in it is empty, like one never filled) |
| related set (`list.related`, G-PCW-18) | `exists` (`where`: a filter on the child rows, naming only the set's `fields`; at least one child row the reader may view, holding the set's fixed `where`, matches it) |
| read-model count | `eq`, `range` (the list's own count under the reader's view) |
| read-model lookup (`read_model.lookups`) | as its `field`'s type above, plus `is_empty`, `is_not_empty` (it reads null where the reader sees no target); a timestamp field as the instant it is (`range`, `relative`), though a list shows it as RFC 3339 text; the display as text: `eq`, `in`, `not_in` (G-PCC-PW1: a unit by its site profile's city, its rooms by `range`) |

- `exists`: `{ "field": "availability", "op": "exists", "where": { "and": [ { "field": "weekday", "op": "eq", "value": "mon" }, { "field": "start_minute", "op": "range", "to": 961 } ] } }`.
  The inner filter is checked against the child blueprint's list contract with the same limits (its terms count with
  the outer ones, the `exists` is one level of depth). A field the set does not name is `list.not_filterable`, an
  `exists` inside another `filter.nested_exists`. Rendered as a correlated `EXISTS` under the reader's own view of
  the child table: a child row they may not view never makes a row match.
- A list's search may look through a related set: `list.search: [participants.party_label]` finds a row by a field its
  child's own list searches (`?q=`), under the same view of the child rows and of the name looked up there. It is no
  filter field. Refused at load for an entity some read as a summary only.
- `range`: `from` inclusive, `to` exclusive, either may be absent. Dates `YYYY-MM-DD`, timestamps RFC 3339.
- `relative`: `span` is `today`, `this_week`, `this_month`, `last_3_months` (the three calendar months ending with this
  one), `this_year`, `last_days` or `next_days` (the last two with `n` ≥ 1). A calendar span (all but the last two)
  takes an optional `back`, 0 to `records.filter_max_back` (12 by default): the same span that many periods earlier (`this_month` with `back: 1` is last
  month), what a dashboard compares the current period with. Bounds are local days in the tenant's zone.
  Bounds are local midnights in the tenant's zone (`tenant.time_zone`), so a week across a daylight-saving change is
  167 or 169 hours. Weeks start on `tenant.week_starts_on`. `last_days n` is the n days ending today (today
  included), `next_days n` the n days starting today.
- `this_term` and `this_school_year` are also spans where a blueprint of the pack declares `calendar:` (tutoring: the
  periods). They cover the days, first and last included, of the agency's own term or school year that holds today:
  of several, the one whose unit is highest in the org tree, then the latest to start. With none today (between two
  terms) the term matches nothing. They are read for every reader alike, so someone who may not read periods can still
  tell the current term's dates from what a filter returns. `list.spans` in `GET /v1/meta/{entity}` says which spans are served.
- `not_in` keeps rows whose field is empty.
- Limits (declared keys with `min`/`max`, platform and pack scope): `records.filter_max_depth` (group nesting),
  `records.filter_max_terms` (terms in one filter, plain `f.<field>` terms included, which add no nesting level),
  `records.filter_max_values` (values in one `in` / `not_in`), `records.filter_max_value_length` (characters of a
  text value).

**References never reveal hidden records.** A value of a reference term only matches target records the caller can
see (the target's view residual, as for `ref:` writes); an id the caller cannot see behaves exactly like an id that
does not exist: same status, same rows, same total.

**Lookups never reveal hidden records either.** A term on a lookup renders the list's own lookup, read under the
caller's view of the looked-up entity: a row whose target the caller cannot see reads null there, so it matches no
value (and does match `is_empty`, as the caller reads it), in the rows and the total alike. `contains` and `starts_with`
ask the looked-up table once, not once a row, for the same answer: 40,000 sessions searched by a name in about 0.2 s
(4 s before).

A search, `contains` and `starts_with` read a text without its accents, ligatures and curly apostrophe, on both sides:
`helene` finds Hélène and `coeur` finds Cœur (`crates/kernel/src/folded.rs`). A text over 100 characters is compared as
written, and `eq` always is. The letters come from Unicode: every accented Latin letter and ligature is read as the
plain ones. An accent alone asks for nothing, and does not count for the least number of letters of `find`.

**Masked fields never answer.** A term on an internal field matches only rows whose internal fields the caller may
see (`view_internal`). A `self_view` field also matches on the row of the caller's own person, where their read shows
it (owner decision V, ADR 004). So a term matches only
values the caller reads unmasked. A list never sorts or searches on a `self_view` or `guardian_view` field (refused at load).

The kernel compiles the filter to SQL inside the caller's view residual: column names come from the catalog, every
value is a bound parameter, and the output goes through the SQL lint (S1).

Refusals (422): `list.not_filterable`, `filter.malformed`, `filter.bad_operator`, `filter.bad_value`,
`filter.nested_exists`, `filter.not_an_option`, `filter.not_searchable`, `filter.too_deep`, `filter.too_many_terms`, `filter.too_many_values`,
`filter.value_too_long`.

`GET /v1/meta/<entity>` serves the operators per filterable field (`list.operators: { field: [op] }`) and the
relative spans (`list.spans`), so clients never re-derive the type → operator table.

### Fields a tenant adds (ADR 038)

`x.<code>` names one, in a term or as `f.x.<code>=`. Its operators follow its declared type and come with its entry of
`own_fields` in `/v1/meta/<entity>`: a text takes `contains` too; a choice is an id (`eq`, `in`, `not_in`), several
choices `contains_any`; all take `is_empty` and `is_not_empty`. The whole term is false on a row where the caller does
not read the field, so `is_empty` and `not_in` tell nothing of a hidden value: here, unlike above, a hidden value is
not an empty one. A field the caller reads nowhere is refused as one that does not exist (`list.not_filterable`).

### Hook for computed columns

Filter terms resolve their field through `filter::operand` (kernel). Today it returns a catalog column. Declared
computed columns (branch `feat/ref-labels`) plug in there as a second operand kind; nothing else changes.

## Saved views

A view is config data: `{ name, role?, definition: { filter?, columns?, sort? } }`, per entity.

- Personal (no `role`): readable and writable by its owner only.
- Shared (`role` set): readable by every holder of that role; created, changed and deleted by the tenant's admin
  roles (`admin.roles`) only (`view.share_not_allowed`, 403).
- Validated against the entity's contract when saved (strict: any refusal above, plus `view.bad_column`,
  `list.not_sortable`, `view.name_invalid`) and again when read. On read a view whose fields were removed or are no
  longer filterable or sortable **degrades**: the broken term, column or sort is dropped and the view carries
  `degraded: [{ code, params }]` (`view.filter_dropped` with `field` and `cause`, `view.column_dropped`,
  `view.sort_dropped`). It never fails.
- Served per reader: reference values the reader cannot see are removed (an `eq` on one is dropped), with
  `view.value_hidden` (`field`, `count`), so a shared view never hands out the id of a hidden record.

```
GET    /v1/views/<entity>            → { items: [ { id, name, role, mine, definition, degraded } ] }
POST   /v1/views/<entity>            ← { name, role?, definition }   → 201 view
PATCH  /v1/views/<entity>/<id>       ← { name?, role?, definition? } → view
DELETE /v1/views/<entity>/<id>       → 204
```

A view the caller cannot read answers 404 (`record.not_found`), whether it exists or not.

## UI blocks (S4)

- `filter-bar@1`: renders the declared filterable fields of a records query with the operators of their kind; its
  state is the `filter` argument of a target table (`targets`). Options come from the entity meta, ref options from
  a typed `QueryRef`.
- `saved-views@1`: lists the views of the target's entity, applies one (filter, columns, sort), shows the degraded
  reasons, saves the current state.

Both are declared in the block schema with typed refs (S5 walk and oracle), and the validator checks their fields
against the pack blueprint list contract (bo-7).

## The values a filter offers (ADR 039)

`GET /v1/records/<entity>/values?field=<field>` answers the values the rows of the list hold in `field`, the most used
first: `{ "values": [{ "value", "label", "count" }], "more": bool }`. It takes the list's own parameters (`q`, `f.<field>`,
`filter`), so a linked filter (site, then department) is the parent's filter sent along. Leave out the filter on `field`
itself, or only the chosen values come back.

- The field is one of `list.filter` that holds a text, an option, a yes or no, a reference or a list of references.
  Who may publish the agency's filters also reads the values of a field the catalogue offers and no filter shows yet, on
  an entity with a page of filters, to choose from them before a publish; as any reader, only those of the rows they see. Everybody else is refused
  (`list.not_filterable`) until it is published.
- `label` is a referenced record's display. An option's words are in `/v1/meta`.
- `find` searches a text, or a reference's display, from `filters.values_find_min` letters.
- `offset` and `limit` page them, at most `filters.values_page_max`. A read longer than `filters.values_ms` is stopped
  (`filter.values_too_slow`, 503). An agency has two such reads at a time, and a process four: another answers
  `filters.busy` (503) at once, and the client asks again.
- Only rows the reader sees count. A value held by hidden rows alone, and a reference to a hidden record, are absent. An
  internal field answers the values of the rows on which the reader reads it, and nothing of the others.
- On a page: `filter-panel@1`, `{ field: <field>, kind: values }`. It reads when the reader opens it, so it costs the
  page nothing; it asks for the list as it stands (its own filter, its tab, the page's period, the panel's other fields,
  not the words typed in the list's search) and again when that list is refreshed, asks again up to three times while the
  server answers `filters.busy`, and sends the chosen values as `in`, or as `contains_any` for a multi-select or a list of
  references (a row counts once under each value it holds). A stored or looked-up text, a closed list or a reference;
  `ui.filter.values_not_listed` refuses any other field.
- A looked-up text (`site_region`) too, as the list shows it to this reader: what they are not shown is no value and no
  count. `/v1/meta` words a looked-up closed list or state (`read_model[].options`), which `find` does not search.
- Not yet: a field the agency added (`x.<code>`), a field of a linked record and an id with no declared reference
  (`actor_id`).

## What an agency may add (ADR 039)

`GET /v1/filter-catalogue/<entity>` lists every filter an agency may add to that entity's list, computed from the
blueprint: its own fields, those of a record it references (`site_id.name`), its counts and lookups, and the fields the
agency added (`x.<code>`). Each has its label, group, looks, operators, `options` (its declared choices, `{ value, label,
retired }`, whether or not a record holds them; a retired one is never picked anew; of an agency's list longer than a
list page, those that may be picked come first and the rest is left out), the pages that show it, and
`refused` when it cannot be chosen: `sensitive` (named in `access.sensitive`, and not in `list.filter`) or `type`. A field of `self_view`
or `guardian_view`, and an internal field of a referenced record, are not listed at all. A count, a lookup and a field
of a referenced record carry the marks of every field they answer by, on the entity that holds it: a lookup of a
sensitive answer is `sensitive` until this list's own `list.filter` names the lookup, and so is every field behind a
sensitive reference until it names the reference. It holds names, never a value,
and answers only who may edit the tenant's settings. Listing a field here enables nothing: the list still filters
by `list.filter` alone until a filter on it is published (k-filter-config).
Beside them, `limits` says what a choice is held to: `per_block`, the most filters in one block
(`filters.per_block_max`), and `find_min`, the letters a search in a filter's values needs (`filters.values_find_min`).

`GET /v1/filter-catalogue/<entity>/cost?field=<field>` says what a filter on an entry would cost on the agency's own
data: `fine`, `slow` (from `filters.slow_ms`) or `refused` (at `filters.refused_ms`, where the database stops it). A field
of the entity's own with an index is `fine` without a test; one the list takes already answers null. A linked record's
field, a count and a looked-up value are read as the list would read them, under the caller's own views. An agency has one
probe at a time, and a process a few: another answers `filters.busy` (503) at once. A request
given up keeps its turn until the database stops the read. Nobody creates an index from here.
The answer is one word: no count, no value, no time.

## The filters an agency chose (ADR 039)

They are the `filters` member of the agency's screen document (`/v1/screen-overlays`), saved and published with the rest
of it. One entry per filter block of a page; its `items`, in order, replace the pack's filters there:

`{ id, field, look, op, values, place, labels, devices, roles, default, locked, parent }`

- `field` is an entry of the catalogue; `look` and `op` are among those it gives, and the look must be able to send the
  operator (`range` for a range or dates, `relative` for date shortcuts, `contains` or `eq` for a text).
- `values`: `all`, `in_use` (a field of the list itself) or `{ "pick": [...] }`, for `chips`, `list` and `search`. A text
  of a linked record, or one the agency added, has only the picked ones.
- `default` is a list for `in`, `not_in` and `contains_any`, one value for `eq` and `contains`, and the term's own
  members for `range` (`from`, `to`) and `relative` (`span`, `n`).
- `devices` and `roles` are values of the pack's `targets.yaml` (`platform`, `audience`).
- `locked` keeps the control from being cleared. It is not a wall: the same list asked without it answers every row.

A publish names every refusal with its place (`filters.0.items.2`): `ui.overlay.filter_field` (`why`: `sensitive`,
`type` or `unknown`), `filter_look`, `filter_operator`, `filter_parent` (missing, or a loop), `too_many_filters`
(`filters.per_block_max`), and the filter's own `filter.*` codes, which here carry `path` too.

A choice or a start value is a record the publisher sees and the field may hold, or a value in use of the agency's own
list: else `filter_value`. In a draft with nothing else to refuse, a filter on a field the pack does not filter by is
timed on the agency's own data: one that is too slow is refused (`filter_slow`), a slow one is published and named in
`slow_filters` of that answer.

A published filter lets that agency's list take its field, for every reader: in `/v1/records/<entity>`, its count, values
and export, and in saved views. Another agency's request on the field is refused as before, and a view that used it is
served without that term once the filter is gone. It opens filtering only: the free search (`q`), `group_by`, distinct
counts and metrics keep the pack's fields. A text field takes `contains` from then
on, a looked-up name too, and one the pack filters by already. A field the running pack marks sensitive or no longer has
is not taken, whatever was published before. Rights are unchanged: an internal field matches only the rows where the
reader reads it.

A term on a field of a linked record (`site_id.name`) matches the rows whose linked record the reader sees and which
matches there. A row whose linked record they cannot see matches nothing, `not_in` included; `is_empty` and
`is_not_empty` are refused, because they would tell a hidden record from none. The short form `f.site_id.name=x`
is refused as `list.not_filterable` for an agency that did not publish it, and with an empty id it reads nothing.

`GET /v1/screens/{entity}/live?platform=` (and `GET /v1/screens/{entity}`) answers `filters`: for each block the agency
set, its filters in order, for the reader's roles and platform. Without `platform`, only those of every device. A block
that is absent shows the pack's filters; one with no items shows none. Left out without a word: a filter on an internal
field for who may read it on no row, one on a linked record they may never see, a count or a lookup made of records
they never read, a value or a default they do not see, and what a pack upgrade took away. `GET /v1/screen-overlays`
lists the last in `stale`, by its place (`filters.0.items.2`). A filter on a record, or on a field the agency added,
that is gone or that the person reading the settings may not see is in `unseen_filters`: which of the two is not said.
`draft_stale` and `draft_unseen_filters` say the same of the draft. An item is the document's own with `label`, in the
reader's language, and `entity`, whose metadata describes the field of a linked record; `labels`, `devices` and `roles`
are not told. A text the agency picked (a town, not a record) is its own wording, served as it is, like a label. A locked filter is
only a control that cannot be cleared: the list asked without it answers every row the reader sees.

`filter-panel@1` draws the filters served for it in place of its own fields, on web, phone web and native: those placed
`shown` first, then those under More filters, each in the order served, under the served label. A look is drawn by the
widget that sends its operator (`chips`, and `list` or `search` with `in`: toggles; `list` or `search` with `eq`: one
choice; `text`; `dates`: a date range; `date_shortcuts`: spans; `yes_no`); a look the renderer does not know falls back
to a list of values or to text by its operator, and one it cannot draw (`range` on a number, a linked record's
reference, whose ids it cannot name) is left out, and its default does not filter the list either. A `not_in` filter
is drawn as choices that say they are left out.
Choices are the field's own options, cut to a picked set in its order; those in use, and those of a field with no list
of its own (a reference, a text), are read from `/v1/records/<entity>/values`, a picked set with its values as the
filter. That route reads stored columns of the list only: a picked set on a linked record's field or a read-model
column is drawn by its own words. The defaults apply on the first open of the page when it holds no filter yet; Reset returns to them; a locked
filter holds its default, shown as fixed, also under a saved view or a filter the page held, those the panel cannot
show included: its terms are sent with them. A value it holds that the first page of values does not list (a default)
is read by itself, so it shows by name; one that no row holds is still drawn, with the field's own label, or for a
reference the record's name, read by its id. Such a value is never shown by its id: "…" while it is read, "A record
not found" when the reader cannot read it. Once unpressed, a value no row holds leaves the panel; Reset brings it back.

A linked filter (one with a `parent` served beside it) reads its choices under the parent's value, as the values route
takes it, and is cleared, with every filter linked below it, when that value changes; a locked one holding its default keeps it,
and so does what is linked below it. While the narrowed choices are read only what the filter holds is offered, with
"…", never the whole list; a busy answer (`filters.busy`) is asked again, twice, and a read that was too slow is not.
When they cannot be read, what it holds stays drawn and the panel says the choices could not be read; when its
parent's value leaves none, a list and chips alike say "None for this choice." The panel takes one filter per field: a
second served on the same field is left out, unless it is locked, as what the agency fixed still filters the list
(of two locked on one field, the first served is kept). Any served filter whose choices cannot be read says so; a read
that fails after one that was answered, as the choices are read again after a command, keeps the choices and the
choice read before.

Not yet in the panel: a number `range`, a linked record's reference, searching values past the first page, values
in use of a linked record's or an agency's own field, and values in use narrowed by the other filters and the list's
own (ADR 039 decision 7; a linked filter's are narrowed by its parent): a value offered may find nothing.

Not yet: the values of a linked record's field are not listed; a saved view takes no term on one; the settings' preview
does not show the filters.
