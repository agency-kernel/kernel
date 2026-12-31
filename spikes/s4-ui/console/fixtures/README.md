# Console fixtures

Each file is the body a planned endpoint answers, so a page switches to the real endpoint without changing shape.
They are read only by the `fixtures` build (dev and tests), under a "fixture data" banner; the product build
compiles them out (`vite.config.ts`). The endpoint each file stands in for is in `src/source.ts` (`RESOURCES`).

| File | Endpoint | Lands with |
|---|---|---|
| `platform-tenants.json` | `GET /v1/platform/tenants` | bo-platform-tenants |
| `platform-tenant-settings.json` | `GET /v1/platform/tenant-settings` | bo-platform-pages (nine items of a local run of the seeded server) |
| `platform-operators.json` | `GET /v1/platform/operators` | on main (`crates/server/src/platform/mod.rs`): `live` |
| `platform-connections.json` | `GET /v1/platform/connections` | on main (`crates/server/src/platform/connections.rs`): `live`; one agency with a failing service, one not reachable right now, one suspended with none chosen |
| `platform-operator-requests.json` | `GET /v1/platform/operator-requests` | on main (`crates/server/src/platform/requests.rs`): `live`; another admin's invitation waiting for a second, one of yours waiting, and a removal done at once |
| `platform-audit.json` | `GET /v1/platform/audit` | on main (`crates/server/src/platform/audit.rs`): `live`; one page, the last (`next` null) |
| `platform-values.json` | `GET /v1/platform/values` | on main (`crates/server/src/platform/values.rs`): `live`; seven registry keys, one of each case the page shows (a set ceiling, a bool, a secret, one read at start, a list, a list with its choices served, a set of automations by id); the seeded server signs no operator token, so no live shape check |
| `platform-overview.json` | `GET /v1/platform/overview` | on main (`crates/server/src/platform/overview.rs`): `live`; counts only, every agency reachable |
| `platform-packs.json` | `GET /v1/platform/packs` | on main (`crates/server/src/platform/packs.rs`): `live`; two built-in packs, one with a new version waiting and one whose waiting version is the same; no live shape check (no operator token) |
| `platform-support.json` | `GET /v1/platform/support` | on main (`crates/server/src/platform/support.rs`): `live`; another operator's long request waiting for a second one, and one of yours that is over; no live shape check (no operator token) |
| `support-grants.json` | `GET /v1/support-grants` | on main (`crates/server/src/platform/support.rs` `of_tenant`): `live`; one agency's grants, one open and one its admins ended early; the seeded server holds none, so the live test reads an empty list |
| `settings-access.json` | `GET /v1/settings/access` (and `/check`, answered from it) | on main (`settings_access.rs`) with its labels (k-access-labels): `live`; the seeded server's answer, kept to six record types with every rule on them (Participation for a rule the kernel gives as text in an exception) |
| `popups.json` | `GET /v1/popups` (and the answers of `PUT /v1/popups/draft` and `POST /v1/popups/publish`) | on main (`popups.rs`, ADR 036 decision 8): `live`; the seeded server's answer after saving and publishing one popup |
| `metrics.json` | `GET /v1/metrics` | k-metrics-list (K-RPT; shape agreed in inbox/krpt 29 Dec): not live, so the product build shows the figures page as not connected; a pack goal, an agency goal, a figure with no goal, and an agency's own measure whose goal is in `metrics.own` (`goal_own` false) |
| `settings-explain-goals.json` | `GET /v1/settings/explain`, as the figures page reads it | on main: `live`; only `metrics.goals`, with the goal of a figure the metrics list leaves out (`attendance_rate`, a module that is off) |
| `settings-explain.json` | `GET /v1/settings/explain` | on main (`crates/server/src/settings_explain.rs`): `live` |
| `messages-failed.json` | `GET /v1/messages/failed` | on main (`crates/server/src/failed_messages.rs`): `live`; two messages not sent, `more` false |
| `settings-connections.json`, `settings-secrets.json` | `GET /v1/settings/connections`, `GET /v1/settings/secrets` | on main (`settings_connections.rs`, `settings_secrets.rs`): `live`; the kinds of `packs/core/connections.yaml`, a provider only where main declares one (`ai-simulator`); the registry's two `secret: true` keys, never a value |
| `settings-deliveries.json` | `GET /v1/settings/connections/{kind}/deliveries` | on main (`crates/server/src/settings_connections.rs`): one per state the page words differently (sent, not sent after 3 tries with its reason, waiting); no recipient and no text, as the server answers |
| (none: the draft lives in the tab) | `GET`/`PUT /v1/config/draft` | bo-config-drafts |

`settings-explain.json`: the endpoint's own shape (`crates/server/src/settings_explain.rs`). One item per
tenant-settable key: `value` and `source` (the effective value and the level it comes from), `default` (the declared
default), `levels` (each level's OWN value, `null` where that level sets none; `targeted` a list of
`{ when, value }`, `[]` when none), `min`, `max` (effective bounds), `ceiling` (the platform value capping a ceiling
key, or `null`), `options` (allowed values, `[]` when open), `org_unit_overrides` (a count), `can_edit`, and the
presentation from `packs/core/config-registry.ui.yaml`: `group` (`{ id, label, order }`), `order`, `risk`, `help`,
`level` (`simple`, `advanced` or `platform`), `sentence` (one `{value}`), `effect`, `words` (a list) (all `null` for a key
the registry does not place; `sentence`, `effect` and `words` also for a key without them). The words here are the
registry's English texts. Labels and help follow `?locale=`. A `secret` key carries no
value at any level. `version` is the tenant's config version. The groups, orders and risks here are the registry's.
| `config-theme.json` | `GET /v1/config/theme` | bo-config-drafts (theme in the tenant config) |

`config-theme.json`: the seeded server's answer (crates/server/src/config_theme.rs): `pack` (the pack's theme as
`packs/<pack>/ui/theme.yaml` holds it: `set`, `schemes`, `sizes`), `colours` (the tokens an agency may set) and
`overlay` (the setting `brand.palette`: the shades the page mixes from the main colour #9c3a1a). The page resolves
them with the core token set through the compiler, so this file holds no compiled value.
| `config-modules.json` | `GET /v1/config/modules` | bo-config-drafts |

`config-modules.json`: the pack's modules (label, `needs`, what each provides; no description yet) and automations (the
module whose records each follows, `null` for records that are always there, and the pack's `mode`: `shadow` writes
and sends nothing whatever the settings say), and the levels of the three keys the page edits: `modules.enabled` (`pack`, `tenant`: `null`
when the tenant has none), `automations.paused` and `automations.shadow` (`platform`, `tenant`). A flow the platform
paused is locked: a tenant can pause more flows, never resume one the platform paused (the registry's rule).
| `config-messages.json` | `GET /v1/config/messages` | bo-config-drafts |
| `settings-automations.json` | `GET /v1/settings/automations` | on main (`crates/server/src/settings_automations.rs`, `crates/kernel/src/automations/doc.rs`): `live`; five live flows of the tutoring pack, with the `tenant:` blocks `crates/server/tests/settings_automations.rs` gives two of them (the pack itself declares none yet): one the agency may turn off with a day range, a schedule with a time range and weekdays and the agency's own time and pause, one it cannot turn off that its list still names, one the platform paused, one in a trial run with a timing the version ignores. No `burst`: the fixtures build has no server draft (the spec's route mock answers one) |

`config-messages.json`: the pack's templates (`packs/<pack>/messaging.yaml`: key, typed `variables`) with, per channel
and language, the pack wording (its default variant's text) and the tenant's (`null`: none), plus the channels, the
languages, the number of test recipients (`messaging.test_recipients`), the sender name (`messaging.sender_name`;
empty: the platform's) and the quiet hours. Each template's `sent_on` is what the seeded server answers: the channels the
pack's steps send it on, each with the one the agency uses instead (none set here).
| `config-versions.json` | `GET /v1/settings/versions` | on main (`crates/server/src/settings_drafts.rs`): `live` |

`config-versions.json`: the endpoint's own shape. `version` is the live one; `items`, newest first, each with
`version`, `reason`, `published_by` (a user id), `published_at`, `restored_from` and `overlay` (every tenant value at
that version). `src/versions.ts` reads it for the pages: a version's change count is the keys whose value differs
from the version before. The server has no planned publish, and publish and restore wait for the draft: the
fixtures build keeps those in the page.

`platform-operators.json`: the endpoint's own shape. `items`, one per operator: `id`, `email`, `role`
(`platform_admin`, `support` or `read_only`), `created_at`, and `you` for the operator asking. It takes an
operator's token (an audience of its own) and no `X-Tenant`.
