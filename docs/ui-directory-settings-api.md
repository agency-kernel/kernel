# Staff directory and agency settings: the API the back-office pages will use

Status: planned (28 Nov 2026). The server half belongs to the onboarding lane, which also builds the account mapping
that display names come from. The pages follow once it lands. The directory is config only (pages, queries, i18n on
the generic blocks, about 1 h). Settings adds one generic `settings@1` block (about 2 h). Nothing here is built yet.

## 1. Staff directory (tutors and other staff)

Served by the generic records edge, so the existing blocks (table, filter bar, detail, saved views, CSV) work as is.

- `packs/tutoring/blueprints/membership.yaml`: `generic_api: true`, **read-only**: no `create` and no `update` list,
  no commands. Writing memberships stays with onboarding and its own routes.
- Read model: `labels: [{ name: display_name, ... }]` from the account mapping (the person's name), and the org
  unit's name, like `learner` has for its site and group. `display: "{display_name}"`.
- List contract: `list: { search: [display_name], filter: [role, org_unit_id], sort: [display_name, role] }`.
- Access: the existing permits are enough for staff. `manager-sees-staff-memberships` and
  `remote-coordinator-sees-staff-memberships` (staff roles only); `coordinator-memberships` (their scope, **every
  role, so parents' `children` lists too**). Strip `children` and `scope` from what the edge returns to anyone
  who is not onboarding, or narrow the coordinator permit's view to staff roles. That is the onboarding lane's
  call (tier 1).
- Scope probes: a manager never gets a parent membership; a coordinator gets only memberships under their scope;
  writes are refused (405 or 403) for every role.

What the pages will ask (the tenant's `tenant.yaml`):

```yaml
q.staff.list: { entity: membership, kind: list, fields: [id, display_name, role, org_unit_id, org_unit_name], args: { f.role: tutor } }
q.staff.one:  { entity: membership, kind: one, fields: [id, display_name, role, org_unit_id, org_unit_name], params: { id: string } }
```

The tutor filter is a list argument, not access: Cedar decides what is visible, and the role filter only narrows
the list. Role values come from the blueprint's closed list, never from renderer code. A tutor's sessions and
sections link through the existing lists with `f.provider_id` and `f.author_id`.

## 2. Agency settings

Not a record: the effective value of each config key the tenant may set (`scopes` includes `tenant` in
`packs/core/config-registry.yaml`).

- `GET /v1/settings`: every key with `tenant` in its scopes, in registry order:
  ```json
  { "items": [
      { "key": "tenant.time_zone", "type": "time_zone", "label": "Time zone",
        "value": "Europe/Paris", "source": "tenant", "default": "UTC", "min": null, "max": null,
        "options": [], "can_edit": true }
  ], "version": 7 }
  ```
  `source` says which layer the value comes from: `platform`, `pack` or `tenant`. `label` is resolved from the
  key's `label` in the caller's locale. `min`/`max` are the effective bounds: a tenant value can only lower the
  platform's. `can_edit` is the Cedar decision on the key for this principal, like the row flags.
- `PATCH /v1/settings` with `{ "version": 7, "values": { "<key>": <value> } }`: the same unit of work and refusal
  codes as records. Typed refusals per key (`config.out_of_range {key, min, max}`, `config.not_tenant_scoped`),
  `?dry_run=true` for live form validation, `409` on a stale `version`, and a trail entry per change. `null`
  removes the tenant value (back to the pack or platform value).
- Access: a Cedar action on a `Settings` resource (the tenant): view for staff, edit for roles listed in
  `admin.roles`. Declared in `routes.yaml` with probe bodies.

Planned UI shape: a `settings@1` block that renders the items with the existing form widgets, chosen by `type`
(`int` → number, `time_zone` → zone picker, `date_list` → dates, `text` with `options` → select). It writes
through the PATCH above and shows each refusal at its key. One page `page.settings`, linked only when the GET is
allowed (link-target pruning).
