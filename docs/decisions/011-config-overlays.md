# 011. Agency config as overlays on immutable ids

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Agencies customise core and pack definitions; core upgrades must not require manual merges, and renames must not lose data.

## Decision

Every entity, field, state and role has an immutable id plus changeable label and API name. Agency config is a list of overlay operations on ids, resolved along core → industry pack → network → agency → branch → team. Every config carries a format version with ordered migrators. Config has draft, staging and live per tenant, a dependency graph, and compiles into a cached, versioned bundle.

## Alternatives considered

- Full copies per agency: merge hell on every upgrade.

## Consequences

- Overlay conflicts must be reported clearly on upgrade.

## How it is enforced or revisited

Config tests per tenant (forms render, flows simulate, every role can act, no dead-end state); dependency graph blocks breaking deletes.

**Added 26 Nov 2026 (lesson H10, branch applies-when):** overlays and values target contexts through one closed
`applies_when` vocabulary, never through keys copied per target.
- **Dimensions** are the kernel's: `programme`, `mode`, `platform`, `audience` (the principal's role set, or how a
  message reached its Party), `org_unit`, `period`, and `kind` (the type of a record, added with lifecycle variants,
  ADR 018). Their **values** come from the pack's `targets.yaml` only: a
  listed, labelled set, or a blueprint field's options (`mode: { field: learner.mode }`); audience values must be
  roles the policies name. Anything else is `config.unknown_target`, at load and at resolution.
- **Audience by slot.** Config values and screens are chosen for a principal: the audience is its role set, and one
  condition may list several roles (`audience: [tutor, coordinator]`, all held). Message variants are chosen for a
  delivery: the audience is `recipient` or `guardian` (the kernel's, mutually exclusive). A value of the wrong kind
  for its slot is refused. A repeated key in `applies_when` is refused.
- **Precedence:** the higher level answers first (tenant, pack, platform, default); within a level, the matching
  entry with the most conditions wins (each listed role counts). A tenant value answers for every target: it
  replaces every targeted pack value of that key, which is deliberate (the tenant's word is final) but means a tenant
  that sets a key loses its per-target variation until tenant-level targeting exists (groups, 26 Dec, below). Two equally specific entries that some context could match together, with
  different values and nothing more specific covering that context, are refused at publish
  (`config.ambiguous_target`), and again at resolution (fail closed). Order never decides.
- A config key varies only by the dimensions its registry entry lists (`targets:`; none by default, so role lists
  read by access code never vary by target: `config.target_not_allowed`). The audience is always the resolved
  principal's (config: `Settings::setting_for`; screens: `Manifest::screen` takes the roles separately) or the
  delivery's (messages); a caller that passes one is refused.
- A key or id that spells a target value (`*_mobile`, `*_in_person`) is refused (`config.target_in_name`): config
  keys, template keys, routes, pages and page nodes.
- **Deferred to a follow-up branch (review of applies-when, F1):** command guards, command input rules
  (`required_when`), derived status rules and alerts do not take `applies_when` yet; a blueprint that writes one
  there is refused as an unknown field, and CEL has no target variables. The shape when they do: an optional
  `applies_when` on the guard, rule or alert, checked by `Vocabulary::check` at load (audience kind `Roles`) and
  evaluated with `targets::resolve` (several rules for one slot) or `AppliesWhen::matches` (one rule), with the
  audience taken from the principal's roles. Until then a mode difference in a rule is written as a CEL condition
  over a record field, never as a copied rule per mode.
- Not yet (tenant-level targeted values: groups, 26 Dec, below): tenant-level targeted values (`config_values` has no condition column) and so `org_unit` / `period` values
  naming tenant records; automations (flows) take `applies_when` through the same `check_slot` / `resolve` once they
  land.

**Added 27 Nov 2026 (planning step 7, branch series-calendars, lessons series-cal-1 to -3):** the org-unit level.
- A key that lists the `org_unit` scope may be set per unit of the tenant's org tree (`org_unit_config_values`, one
  value per unit and key, admin-only, for units the tenant's closure holds: else `config.unknown_org_unit`).
- Read with `Settings::setting_at(ctx, key, unit)`: `inherit: nearest` (default) takes the value set at the unit or
  its nearest ancestor, then the tenant level and below; `inherit: union` (list keys only) adds every unit list of
  the branch to the tenant level's value. Only the unit's own branch is read: never a sibling's or a child's
  value. A `ceiling` key's unit value is held to the platform value like a tenant value.
- This is a level, not a target: `applies_when: { org_unit: ... }` (pack values naming units from `targets.yaml`)
  is unchanged. Precedence is now unit (nearest first), tenant, pack, platform, default.
- Not yet: the user level; unit values for keys that also vary by target (a key read with `setting_at` resolves
  its tenant level with no caller targets); a scoped right for site managers to set their own units.

**Added 23 Dec 2026 (f-app-language part 2, branch app-language-2, lesson kgap-app-language-2):** `member_of`.
- A `text` key may name a `text_list` key: `member_of: <key>`. While that list's value is not empty, the key's value
  is one of its values (an agency's default language among the languages it offers). An empty list allows any value
  of the key's own type.
- Checked at load (the declared defaults and the pack's values) and on every tenant write: the settings document,
  a draft's save and its publish (again, as bounds are), a restore of an old version, and `set_tenant_setting`. The check reads the values the
  write leaves (the changed one, else the tenant's, else the pack's and platform's) and refuses with
  `config.not_member {key, list, value}`, every refusal at once.
  On the settings document it runs after the version check, so a stale form is told it is stale.
- Only for keys no org unit sets, the key and its list both: the kernel checks tenant writes, so a unit's value would
  never be checked. Refused at load.
- A reader of such a pair still copes with a value outside the list, for values stored before the check: the
  languages read falls back to the first offered.

**Added 26 Dec 2026 (row k-config-groups, owner decision of 23 Dec): groups, the tenant's targeted values.**
An agency sets a value for the whole agency and another for a group of its own. Today a tenant value replaces
every per-target pack value of its key, and only the keys with the `org_unit` scope can differ by site.
- **A group** is tenant config: an immutable id, a label, and conditions on the vocabulary above. It is never a
  list of people, and nobody keeps it by hand. The conditions are on `mode`, `programme`, `audience` and
  `org_unit`, each with one or more values. A context matches a condition when its value is one of them. `audience`
  matches as above: every listed role held. An `org_unit` value is a unit of the tenant's own tree; it matches that
  unit and every unit under it (the closure), never a sibling. A group holds in a context when all its conditions
  match. A group with no condition is refused: that is the agency value.
  Values are checked like the pack's: `config.unknown_target`, or `config.unknown_org_unit` for a unit the tenant
  does not have. No group id spells a target value (`config.target_in_name`).
- **Which keys take groups.** A key takes a group only if its registry entry lists every dimension the group
  conditions on (`targets:`, the same list as for the pack's targeted values; `org_unit` listed means groups of
  sites). Otherwise the write is refused with `config.group_not_allowed {key, group, dimension}`. A key with the
  `org_unit` scope (the unit level of 27 Nov) does not also list `org_unit` in `targets:`; this is refused at load,
  so no key varies by site in two ways. Those keys keep the unit level until a later branch moves them.
  A pack value (`targeted:`) of a key with the `tenant` scope may not name `org_unit` either: that key reads its
  site as a unit of the agency's own tree, so a pack's site word would load and never apply. It is refused at
  load; the 27 Nov pack values by site stay for keys without the `tenant` scope, held to the vocabulary.
- **Precedence:** group, then tenant (the agency), pack, platform, default. At the group level, the read takes the
  value of the group that holds in its context. Two groups can both apply when every dimension they both condition
  on lets one context match both:
  - for `mode` and `programme`, a value is in both lists;
  - for `org_unit`, one unit is inside the other;
  - for `audience`, always. One principal can hold every role of both, because the kernel declares no roles that
    exclude each other. So `audience: [coordinator]` and `audience: [tutor]` overlap: one person can be both.
  A dimension only one of them conditions on does not separate them. Publish refuses two such groups that give one key different values
  (`config.ambiguous_group {key, groups}`), whichever is more specific; it names one such pair per key, and the
  next save shows the next. "Publish" here is a save, publish or restore of a draft: `PATCH /v1/settings` writes
  only agency values, which cannot make two groups overlap, and the read still fails closed. A read that still finds two disagreeing
  groups (a unit moved under another since the publish) fails closed with the same reason. Neither order nor
  specificity decides: two people at one screen must not have to work out which group is the more specific one.
  This is the rule for equally specific pack entries above. The unit level keeps its nearest-unit-wins reading;
  groups never take it.
  A unit moved after a publish can make two published groups overlap. The settings read then flags the pair
  (`ambiguous: [groups]` on the key). The next publish refuses it, because it checks overlap against the tree as
  it is at that publish. A move in the org tree is not refused for this.
  Accepted: "a site, except one of its schools" cannot be written yet. It takes groups that do not overlap.
- **The context of a read** is the one targeted pack values use: the principal's roles, and the targets of what
  the read is for: the mode, programme and unit of the record the request acts on, or the principal's own unit. The
  kernel resolves them from that record and from the principal, never from the request: a mode, programme or unit
  sent in a body or a query is never a target. Otherwise a caller could name the target of a laxer group. A read of a key that takes groups must name its value
  for each dimension the key lists, or say it has none (`config.target_missing`). So a caller cannot skip a stricter
  group by leaving its target out. A group conditioned on a dimension the read has no value for does not hold.
- **Safety keys.** A registry entry may say `safety: lower` or `safety: higher`, the direction that is stricter. It
  is for `int` keys only; any other type is refused at load. The value read is the strictest of every value that
  applies: each group that holds, the agency's, the pack's, the platform's, the default. It is not decided by
  precedence, so the order of the values cannot change it, and the ambiguity refusal does not apply to these keys.
  No pack, agency, group or unit value of a safety key may be weaker than the platform value. Writes and publish
  refuse such a value (`config.weaker_than_platform {key, limit}`), and a read still holds a stored value to a
  platform value the host made stricter later. `ceiling` keys are unchanged: they clamp at read.
- **Storage and lifecycle.** The tenant tables `config_groups` (id, label, conditions) and `config_group_values`
  (group, key, value) sit behind the tenant wall like `config_values`. A draft's `changes` holds groups and group
  values beside values. Publish checks them all at once: bounds, `member_of`, `group_not_allowed`, ambiguity and the
  platform limit. It writes one version, and history, restore and the audit row work as for values. Deleting a group
  deletes its values in the same publish. A group naming a unit that is gone holds nowhere, and the settings read
  flags it.
- **What a read shows.** The settings read and the explain answer name the group a value came from
  (`level: group, group: <id>`). For a safety key, they list every value that applied and mark the one taken.
- **Limits:** `config.groups_max` (groups per tenant) and `config.group_values_max` (values per group). Each is a
  platform limit with a declared min and max, and a tenant can only lower it.
- Not yet: groups for screens, overlays and message variants (groups set config values only); exceptions inside a
  group; `period` and `kind` conditions; moving the unit-level keys to groups; the user level.
