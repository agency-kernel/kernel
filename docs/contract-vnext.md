# Contract vnext

Frozen by the merge queue from v298 or later (it numbers it when the branch lands). Changed: `http.json`.

## What changed

- `GET /v1/settings/explain`: each item gains `levels.groups` (the agency's groups that set the key:
  `{group, label, when, value}`, empty for a secret key), `safety` (`lower`, `higher` or null), `ambiguous` (a pair of
  groups that can both apply and disagree in today's tree, after a unit move; else empty) and `units_gone` (the key's
  groups that name a unit the tree no longer has). A safety key's `value` and `source` are its strictest level, as
  a read takes it, not the precedence winner. `kernel::config_explain::ExplainItem` gains the same four fields.
- `GET /v1/settings/explain?entity=<entity>&id=<id>`: the same answer, and per item `in_record`, the key's read for
  that record: `{value, level, group, applied}`. `level` is `group` (then `group` names it), `tenant`, `pack`,
  `platform` or `default`; `applied` lists every value that applied to a safety key, most specific first, each
  level once (a group, the agency's, the pack's, the platform's, the default, each where it is set), and
  `level`/`group` mark the one taken. The whole answer is read in one moment. A read that fails closed is
  `{refused: {code, params}}` (for example `config.ambiguous_group`). The targets are the record's and the
  principal's, never the query's. A record the caller cannot read is 404. An `entity` without `id`, or the other way round, is 422 `field.missing`. A secret key's
  `in_record` is null.
- `GET /v1/settings`: each item gains `ambiguous` and `units_gone`, as in the explain answer. A safety key's `value`
  and `source` are its strictest level there too, and its `min`/`max` stop at the platform value
  (`kernel::settings::SettingItem` gains the two fields). Neither tenant-wide answer has a group level: no record
  is there for a group to hold in; only `in_record` names one.

## Who must follow

- A console that shows the explain answer lists `levels.groups`, and shows `ambiguous` and `units_gone` as
  warnings to fix. A struct literal of `ExplainItem` adds the five fields (`in_record` too), one of `SettingItem` the
  two.
