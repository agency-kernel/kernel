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
  that sets a key loses its per-target variation until tenant-level targeting exists. Two equally specific entries that some context could match together, with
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
- Not yet: tenant-level targeted values (`config_values` has no condition column) and so `org_unit` / `period` values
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

