# Console fixtures

Each file is the body a planned endpoint answers, so a page switches to the real endpoint without changing shape.
They are read only by the `fixtures` build (dev and tests), under a "fixture data" banner; the product build
compiles them out (`vite.config.ts`). The endpoint each file stands in for is in `src/source.ts` (`RESOURCES`).

| File | Endpoint | Lands with |
|---|---|---|
| `platform-tenants.json` | `GET /v1/platform/tenants` | bo-platform-tenants |
| `settings-explain.json` | `GET /v1/settings/explain` | bo-settings-explain |
| (none: the draft lives in the tab) | `GET`/`PUT /v1/config/draft` | bo-config-drafts |

`settings-explain.json`: one item per tenant-scoped key, in registry order within its group: `value` and `source`
(the effective value and its level), `levels` (platform, pack, targeted, tenant; `null` where unset), `min`, `max`
(effective bounds), `ceiling` (the platform value capping it, or `null`), `allowed`, `org_unit_overrides`,
`can_edit`, and the presentation fields `group`, `group_label`, `help`, `risk`, `order`. A `secret` key carries no
value at any level. `version` is the tenant's config version.
| `config-theme.json` | `GET /v1/config/theme` | bo-config-drafts (theme in the tenant config) |

`config-theme.json`: `pack` (the pack theme as `packs/<pack>/ui/theme.yaml` holds it: `set`, `schemes`, with its id
and version) and `overlay` (the tenant's values, same shape). The page resolves both with the core token set through
the compiler (`compileTheme`), so this file holds no compiled value.
