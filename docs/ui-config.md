# Configurable UI layer: research and design input

Status: research input for ADR 012 (server-driven UI), 26 Nov 2026. §2.2 updated after spike S4 (size-class overrides do not cascade).
Builds on: ADR 004 (Cedar, one decision drives routes, list filters, field visibility, navigation), ADR 009 (WASM
plugins), ADR 011 (overlays on immutable ids, format version + migrators, draft/staging/live, compiled bundle),
ADR 012 (renderer + component registry, client capability negotiation), ADR 015 (CEL everywhere), ADR 020 (core never
knows an agency), domain model v1 (Party, OrgUnit, Engagement, Occurrence, Participation, Report, Task, Invoice...).

---

## Lessons from two production apps (audit, 26 Nov 2026)

We read two existing products of the target kind (a role-based mobile app, about 115 screens, and a web
back-office) to see what a configurable UI must absorb. Patterns only; no code or names were taken.

- **Role and mode are encoded as code structure.** Route trees per role, near-identical tab layouts per role, and
  whole duplicated page trees per delivery mode (on site / remote). Roughly a third of the screens differ only by
  role, mode or field set. → Variants are *selections of one page* (`screens.yaml`), never copies.
- **Simple entities cost about 1,500 lines each** (list + filters + row + card + detail + create + edit + page
  wrapper), almost all derivable from the entity schema. → List, detail and form blocks are generated from the
  manifest; only overlays are written.
- **Forms have no engine.** Field lists, validation and wizard steps are hand-written per screen, in files of
  1,000 to 3,500 lines. → One form block driven by manifest fields, validation rules as data, steps as layout.
- **Half-configured layers rot.** A server-driven layer existed (menus, KPI cards, dashboard order and widths,
  action buttons per role), but with an untyped `config`, legacy permission aliases and routes still in code; the
  client cached permissions in local storage across roles. → Typed, versioned block config; permissions never
  cached client-side as truth; cache keys include tenant, role set and mode.
- **No layout primitives, styles per screen.** Hundreds of files with their own style sheets, raw colours,
  inline styles despite a rule against them, ad-hoc media queries. → Spacing and colour only from tokens; layout
  only from the primitives; lint rejects the rest.
- **Two patterns worth keeping:** branding served at runtime (colours, logos, fonts, light/dark), and an
  exhaustive type → renderer registry that hides unknown types. Both become core rules.
- **No i18n, strings inline.** → Keys from day one, with per-tenant label overrides.

## 0. What current practice says (short)

| Source | What they do | What we take |
|---|---|---|
| Airbnb Ghost Platform | UI described as **sections** (self-contained UI units), **screens** (where and how sections appear: layout) and **actions** (interaction). One shared GraphQL schema for web, iOS and Android. | Three separate concepts: block, layout, action. One typed schema, generated clients. |
| Yelp CHAOS (2024–2026) | JSON interface definition is the single source of truth; a bridge library is generated for Kotlin, Swift, Python, TypeScript; every breaking component change bumps the major version **and** ships a `migrate()`. Tied to their cross-platform design system. | Block contracts defined once, types generated for Rust + TS; versioned blocks with migrators. |
| Lyft | Server-driven UI framework on top of one product design language across Android, iOS and web; declarative UI toolkits (Compose) made backend-driven changes cheaper. | SDUI only works on top of a strong design system; the config picks components, never styles. |
| DoorDash | A dedicated SDUI platform team building SDKs for web, Android, iOS; second attempt focused on generic, reusable components after a first attempt struggled. | Generic blocks beat bespoke per-screen components. |
| Thoughtworks Radar | Warns of "horrendous, overly configurable messes" in SDUI. | Keep the vocabulary small and opinionated. |
| Microsoft Adaptive Cards | Card declares a schema `version`; elements declare `requires` (feature → min version) and a `fallback`; a **HostConfig** tells each host how to render (spacing, fonts, colours). | Our capability negotiation: `requires` + `fallback` per block; host config = tokens + density per client. |
| Shopify Online Store 2.0 | JSON templates are pure data: an ordered list of sections + settings; sections declare a schema with settings, blocks and presets; `@app` blocks let apps inject blocks into sections that allow them; hard limits (25 sections per template, 50 blocks per section). | Templates as data, presets, "slot accepts which blocks", plugin blocks only where a slot allows them, hard size limits. |
| JSON Forms | Data schema (JSON Schema) separate from UI schema; layouts (Vertical/Horizontal/Group/Categorization) and controls with `scope`; **rules** (SHOW/HIDE/ENABLE/DISABLE) on any element. | Forms derive from the manifest's typed fields; rules = presentation only. |
| react-jsonschema-form | `uiSchema` overlays widgets/order on a JSON Schema. | Form layout as an overlay on the entity schema, not a copy. |
| Formily | Schema nodes carry `x-component`, `x-decorator`, `x-reactions` (field linkage). | Linkage declared, not scripted; we use CEL instead of JS expressions. |
| Retool | 12-column grid; a separate, narrower 12-column grid for mobile, with a desktop/mobile toggle (two layouts to maintain). | A 12-column grid is familiar to admins, but two parallel layouts drift: prefer one tree with per-breakpoint overrides. |
| Appsmith | "Intent-driven" auto-layout: the layout engine reflows two columns into one on mobile. | Reflow by default; the admin states intent, not pixels. |
| Budibase | Screens built from nested components (data provider, repeater, form); containers in grid (free placement) or flexbox (rows/columns) mode; fixed, non-editable breakpoints. | Fixed breakpoints owned by the core are fine and simpler to test. |
| Builder.io / Plasmic | Teams register their own code components with typed inputs; the visual editor only composes registered components; React Native SDK exists with partial feature coverage. | Registry with typed props is the plugin contract; the editor only offers registered blocks. |
| W3C Design Tokens (DTCG) 2025.10 | First stable format (Oct 2025), `.tokens.json`, plus a Resolver module for sets/modes (themes). Not a W3C standard, but stable for production. | Theme tokens in DTCG format; modes for brand, light/dark, density. |
| CSS container queries | Baseline "widely available" (Chrome/Edge 105, Firefox 110, Safari 16). | Blocks adapt to the width they get, not the device. |
| Android window size classes | Width classes: compact < 600dp, medium 600–840, expanded 840–1200, large 1200–1600, extra-large ≥ 1600; explicitly not "isTablet" logic. | Our breakpoints = these size classes, measured on available width. |
| React Strict DOM | Meta's subset of React DOM that renders to native UI on React Native (StyleX on web); still experimental, not all features on native. | Promising for shared primitives; do not make it a hard dependency yet. |
| WCAG 2.2 | 1.4.10 Reflow (content usable at 320 CSS px wide), 2.5.8 Target size min 24×24 CSS px (44×44 is AAA and the touch norm). | Validator rules: every layout must reflow to compact; density cannot shrink targets below 24 (44 on touch). |

---

## 1. Three candidate models

### A. Fixed page templates with named slots

The core ships a small set of page templates (`list-detail`, `record`, `dashboard`, `wizard`, `calendar`). Each has
named slots (`header`, `main`, `aside`, `footer`...). Config fills slots with blocks (Shopify OS 2.0 style).

- Pros: very safe and predictable; easy a11y and responsive behaviour (each template is hand-tuned in code); smallest
  payload; easiest Studio (pick template, drop blocks into slots); easiest screenshot testing (templates × sizes).
- Cons: requirement (b) fails at the edges: a second agency that wants a three-pane dispatcher console, a split
  "today + map" field view or a different page structure needs a new template = code. Templates multiply over time
  (each new layout request becomes a template).

### B. Block tree with layout primitives and responsive rules (recommended)

A page is a tree: a small set of **layout primitives** (`stack`, `columns` on a 12-column grid, `split`, `tabs`,
`region`, `repeat`) whose leaves are **blocks** from the registry (list, table, detail, form, tile, timeline,
calendar, map, plugin...). Each node may carry **per-size-class overrides** limited to a closed set of properties
(span, order, hidden, variant, collapse-to). Templates from A survive as **presets**: named, versioned starting trees
an agency can use as is or overlay.

- Pros: meets (b): navigation, page structure, positions and density all change with data; still a closed vocabulary
  (Airbnb/Yelp/Lyft all converge on "registered components + layout", not free layout); maps cleanly to both CSS
  (flex/grid/container queries) and React Native (flexbox via Yoga), so one schema renders to both; reflow is a
  property of the primitives, so WCAG reflow is enforced by construction; overlays (ADR 011) work on a tree with
  stable node ids.
- Cons: more to validate (depth, sizes, breakpoint coverage); Studio editor is harder than A (a tree editor with
  drag-in-slot, not a canvas); admins can still build bad pages, so presets + lint warnings are needed.

### C. Free-form canvas (absolute or grid-cell positioning per breakpoint)

Admins place components on a canvas, with x/y/w/h per breakpoint (Retool classic, Budibase grid mode).

- Pros: maximum visual freedom; familiar to people who used app builders.
- Cons: a separate layout per breakpoint drifts (Retool's own mobile layout is a second grid to maintain);
  reading/focus order becomes arbitrary (a11y: DOM order vs visual order, WCAG 1.3.2 / 2.4.3); poor reflow at 320 px;
  React Native has no natural absolute-grid equivalent, so web and mobile diverge; huge test surface; payload grows with
  breakpoints × elements; pixel tweaks invite one-off designs that the design system cannot keep consistent.

### Comparison for our case

| Criterion | A templates | B block tree | C canvas |
|---|---|---|---|
| (a) per agency/role/device screens from config | yes | yes | yes |
| (b) completely different organisation without code | partial (new template = code) | **yes** | yes |
| (c) responsive web + RN from one schema | strong | **strong** (flex/grid both sides) | weak on RN |
| (c) a11y by default (order, reflow, targets) | strong | **strong** (order = tree order) | weak |
| (d) safety (no widening) | same mechanism for all three: server-side pruning + API enforcement | | |
| testability (state space) | small | **medium, bounded by limits** | large |
| Studio effort | low | medium | high |
| Fit with overlays (ADR 011) | good | **good** (stable node ids) | poor (coordinates conflict) |

**Recommendation: B, with A's templates as presets and C rejected.** Concretely: closed set of 6 layout primitives,
5 size classes owned by the core, per-node overrides limited to a whitelist, presets for common pages, and the shell
(navigation chrome, auth, offline banner, error pages) stays in code but is *configured* by data (nav pattern,
items, density, brand).

---

## 2. Schema sketch (YAML, format `ui/1`)

Principles first:

1. **Config chooses, never computes access.** Every block points at a typed query and every button at a kernel
   command by id. The server runs Cedar for both. Visibility rules in the UI config are presentation filters that can
   only *remove* things.
2. **The server resolves, the client renders.** The UI bundle is compiled (with the rest of the tenant bundle, ADR 011)
   and then *resolved per request* into a screen document for `(bundle hash, principal's role set + scope, size class
   family, client capability set, locale)`. Resolution prunes nodes the principal cannot use (Cedar) and nodes the
   client cannot render (capabilities → fallback).
3. **Data and layout travel separately.** The screen document carries layout + query ids + params; data comes from
   the typed query endpoints (with per-row `can` flags). Layout caches long, data caches short.
4. **Stable ids everywhere.** Every node has an immutable `id`, so overlays (`after: tasks_tile`, `hide: map`) and
   migrators work.

### 2.1 Theme tokens (DTCG 2025.10 format, with resolver modes)

```yaml
# packs/core/ui/tokens.core.tokens.yaml   (authored in YAML, compiled to .tokens.json, DTCG 2025.10)
$schema: https://www.designtokens.org/schemas/2025.10/format.json
color:
  brand:
    primary:   { $type: color, $value: { colorSpace: srgb, hex: "#2457d6" } }
    onPrimary: { $type: color, $value: { colorSpace: srgb, hex: "#ffffff" } }
  surface:
    base:   { $type: color, $value: "{color.neutral.0}" }
    raised: { $type: color, $value: "{color.neutral.50}" }
  status:
    danger:  { $type: color, $value: { colorSpace: srgb, hex: "#b42318" } }
    success: { $type: color, $value: { colorSpace: srgb, hex: "#067647" } }
space:   # base scale; density modes multiply it
  1: { $type: dimension, $value: { value: 4,  unit: px } }
  2: { $type: dimension, $value: { value: 8,  unit: px } }
  3: { $type: dimension, $value: { value: 12, unit: px } }
  4: { $type: dimension, $value: { value: 16, unit: px } }
  6: { $type: dimension, $value: { value: 24, unit: px } }
radius:
  card: { $type: dimension, $value: { value: 8, unit: px } }
font:
  family:
    body:    { $type: fontFamily, $value: ["Inter", "system-ui", "sans-serif"] }
  size:
    body:    { $type: dimension, $value: { value: 16, unit: px } }   # floor enforced: >= 14 compact, >= 16 touch
control:
  height:
    md: { $type: dimension, $value: { value: 40, unit: px } }

# resolver: modes the tenant may pick or the user may switch
resolver:
  modes:
    scheme:  [light, dark, high-contrast]
    density: [compact, comfortable, spacious]   # compact: space × 0.75, control.height.md 32 (web pointer only)
  constraints:                                  # validator rules, not tokens
    min_target_px: { pointer: 24, touch: 44 }   # WCAG 2.5.8 (AA) / 44 on touch devices
    min_contrast:  { text: 4.5, large_text: 3.0, ui: 3.0 }
```

```yaml
# tenants/<agency>/ui/theme.overlay.yaml   (agency only overrides values, never adds new token names)
format: ui/1
extends: packs/core/ui/tokens.core
set:
  color.brand.primary: "#0f766e"
  font.family.body: ["Atkinson Hyperlegible", "system-ui", "sans-serif"]
defaults: { scheme: light, density: comfortable }
assets:
  logo: asset://brand/logo.svg          # uploaded, scanned, served from our CDN; no external URLs
```

**An agency's own colours at run time** (setting `brand.palette`, type `palette`): `{ "set": { "ref.color.primary.600":
"#0f766e" }, "schemes": { "dark": { ... } } }`. Only the solid colours of the palette (`ref.color.*`), each as `#rrggbb` (capital
letters are taken too); every other token follows them. The server refuses a value that leaves a text under the least contrast in any scheme or size
class (`theme.contrast_low`), with the compiler's own rules (`crates/manifest/src/theme.rs`; both run
`crates/manifest/tests/theme.cases.json`). It is drafted, published and restored like any setting. `GET /v1/config/theme`
gives the pack's look, the colours an agency may change and its own. A new pack version whose look leaves a stored
palette unreadable is reported by the pack upgrade's dry run (`upgrade.value_refused`); the stored colours stay as they
are until the agency changes them. Over a pack that chooses a look (`look: modern`), the ground is that look with the
pack's `brand`, mixed on the server as the compiler mixes it (`crates/manifest/src/look.rs`, the `looks` of the same
cases), and an agency may also change the colours the look mixes that are not in the palette (`color.brand.text`,
`sheet.frame`, `panel.background`): per scheme, since `set` goes over the look's dark values too. A release that changes the core tokens leaves them as they are too, and no dry run
reports it: its author checks the stored palettes.

The app shows them with no new build: the server answers the build's theme files (`/app/theme/<name>/*.json`) with every
colour drawn from the pack's look and the published palette (`crates/server/src/look.rs`), the signed-out page included,
at a page load after `ui.look_cache_seconds`. They replace the colours a build set in its own overlay (`set`, `schemes`,
and the `brand` it gives a look), so what is shown is what was checked. An agency with no palette, or one that a newer
pack's look made unreadable, gets the files as built, and so does a build whose look comes from another pack than the
server's (`theme/<name>/pack.json`), or is another look than its pack's (an agency's own `look`): the palette is checked
over the server's pack only. When the database does not answer, the app opens after `ui.look_wait_ms` with the last
colours known, or as built.

**An agency's own logos and tab icon at run time** (setting `brand.pictures`, type `pictures`): `{ "logo": { "full": {
"light": "<sha-256>", "dark": ... }, "mark": { ... }, "icon": { ... } }, "favicon": "<sha-256>" }`. A picture is uploaded
first (`PUT /v1/config/theme/pictures`, the raw bytes; the answer gives its digest) and shown to those who see the
settings (`GET /v1/config/theme/pictures/<sha-256>`), then named in the setting. A scheme without its own logo takes the
light one. Once published, `brand.json` names it in place of the built one, and it is served with the app
(`theme/<name>/logo/<sha-256>.<ext>`). Rules: ADR 031, decision 7. The brand's fonts and call backgrounds, and the
installed app's icon (the web app manifest), stay the build's.

**The same look in emails** (`crates/server/src/message_look.rs`): once an agency has published a palette, a `full` logo or
its own line, its emails show its main colour as a line at the top, its light `full` logo (PNG or JPEG, sent inside the
message; its name when it has none, or a WebP, which not every mailbox shows) and `brand.message_footer` below the text,
in the text part too. The words stay those of `messaging.texts`. An agency that published none of these sends the text
alone, and one whose look cannot be read within `messaging.look_wait_ms` leaves without it.

### 2.2 Size classes and responsive rules (owned by the core, not by agencies)

```yaml
# core, fixed: measured on the width available to the shell (web: container queries; RN: onLayout / useWindowDimensions)
size_classes:
  compact:  { max: 599 }     # phones, split-screen
  medium:   { min: 600,  max: 839 }    # small tablets, foldables
  expanded: { min: 840,  max: 1199 }   # tablets landscape, small laptops
  large:    { min: 1200, max: 1599 }
  xlarge:   { min: 1600 }
# per-node overrides use `at:` with these keys only; anything else is a validation error
override_keys: [span, order, hidden, variant, collapse, columns, density, sticky]
# `at:` overrides apply only to the size class they name: no cascade (amended after spike S4, 26 Nov 2026).
#   `at: { compact: { collapse: stack } }` means "on phones"; hiding a node on several classes lists each class.
# per-class values (`span`, `views`, `columns` given as { compact: 12, expanded: 6 }) cascade mobile first:
#   a value at a smaller class applies upward until another class sets one.
```

Blocks themselves also respond to *their own* width (container queries on web, measured width on RN): a table at
< 480 px of its own width renders as a card list without any config. Config only states intent (`collapse: cards`).

### 2.3 Navigation

```yaml
# tenants/<agency>/ui/navigation.yaml
format: ui/1
id: nav.main
pattern:                         # shell chrome per size class: closed set
  compact:  bottom-tabs          # max 5 items, rest goes to "More"
  medium:   rail
  expanded: sidebar
  large:    sidebar
items:
  - id: today
    label: { t: nav.today }      # translation key; literal labels only for agency-defined text
    icon: calendar-day           # from the core icon set
    route: page.today
  - id: clients
    label: { t: nav.clients }
    icon: users
    route: page.clients
    requires_query: q.parties.list          # item is pruned if the principal cannot run this query (Cedar)
  - id: billing
    label: { t: nav.billing }
    icon: receipt
    route: page.invoices
    show_if: "principal.has_capability('billing.view')"   # CEL, presentation only; API still checks
    group: admin
  - id: help
    kind: link
    href: https://help.example.org          # validator: https only, host on tenant allow-list
groups:
  - { id: admin, label: { t: nav.group.admin }, collapsed: true }
quick_actions:                   # FAB on compact, header buttons on larger
  - command: occurrence.create
    label: { t: action.new_session }
```

### 2.4 Typed queries and commands (declared in the manifest, referenced by the UI)

```yaml
# tenants/<agency>/queries.yaml   (typed against the compiled blueprint; the server adds the Cedar residual filter)
queries:
  q.occurrences.mine_today:
    entity: occurrence
    where: "self.window.start.date() == now().date() && principal.party in self.providers"  # CEL, type-checked
    order: [window.start]
    fields: [id, title, window, location, state, engagement.beneficiary.display_name]
    page: { size: 50 }
    offline: { sync: true, horizon_days: 7 }      # feeds the sync rules (ADR 016)
  q.parties.list:
    entity: party
    params: { search: { type: string, max: 80 }, org_unit: { type: ref<org_unit>, optional: true } }
    where: "params.search == '' || self.display_name.contains(params.search)"
    fields: [id, display_name, kind, primary_contact.phone, tags]
    page: { size: 25, max: 200 }
# commands come from the kernel's action vocabulary (ADR 004); the UI only references them by id:
#   occurrence.create, occurrence.check_in, occurrence.complete, report.submit, task.assign, invoice.send ...
```

### 2.5 A page with regions and blocks

```yaml
# tenants/<agency>/ui/pages/engagement.yaml
format: ui/1
id: page.engagement
route: /engagements/:id
title: { bind: q.engagement.one.title }
params: { id: { type: ref<engagement> } }
preset: record                                # optional starting tree; overlays below patch it by node id
data:                                          # page-level queries, run in parallel
  eng:      { query: q.engagement.one, args: { id: "params.id" } }
  upcoming: { query: q.occurrences.by_engagement, args: { engagement: "params.id", from: "now()" } }
layout:
  type: split                                  # primary + secondary pane
  id: root
  ratio: 8/4
  at: { compact: { collapse: stack } }         # one column on phones: primary first, then secondary
  primary:
    - type: block
      id: header
      block: record-header@1
      props:
        source: eng
        title: display_name
        subtitle: [service.name, state]
        badges: [{ field: state, tone_map: { active: success, paused: warning, closed: neutral } }]
      actions:                                  # rendered as buttons/menu; enabled from row.can.<command>
        - command: engagement.pause
          confirm: { t: confirm.pause }
        - command: task.create
          args: { subject: "eng.id" }
          presentation: menu
    - type: tabs
      id: main_tabs
      at: { compact: { variant: scroll } }    # one size class; `variant: scroll` on the node is every size
      tabs:
        - id: tab_sessions
          label: { t: tab.sessions }
          children:
            - type: block
              id: sessions_table
              block: table@2
              props:
                source: upcoming
                columns:
                  - { field: window.start, format: datetime-short, sort: true }
                  - { field: title }
                  - { field: state, format: badge }
                  - { field: providers, format: avatars, at: { compact: { hidden: true } } }
                row_action: { route: page.occurrence, args: { id: "row.id" } }
                collapse: cards                   # below 480 px of its own width
                empty: { t: empty.no_sessions, action: { command: occurrence.create, args: { engagement: "eng.id" } } }
        - id: tab_reports
          label: { t: tab.reports }
          children:
            - type: block
              id: reports_timeline
              block: timeline@1
              props:
                query: q.reports.by_engagement
                args: { engagement: "params.id" }
                item: { title: occurrence.title, time: signed_at, body: summary }
        - id: tab_billing
          label: { t: tab.billing }
          show_if: "principal.has_capability('billing.view')"   # presentation only
          children:
            - type: block
              id: invoices
              block: table@2
              props: { query: q.invoices.by_engagement, args: { engagement: "params.id" } }
  secondary:
    - type: block
      id: summary
      block: detail@1
      props:
        source: eng
        sections:
          - { label: { t: sec.people }, fields: [beneficiaries, requester, payers] }
          - { label: { t: sec.agreement }, fields: [agreement.validity, entitlement.balance_hours] }
    - type: block
      id: balance_tile
      block: tile@1
      props:
        query: q.entitlement.balance
        args: { engagement: "params.id" }
        value: hours_left
        format: hours
        threshold: { warn: "value < 4", danger: "value <= 0" }   # CEL over the tile's own value
    - type: block
      id: video
      block: plugin:video-room@1               # plugin block, see 4.6
      props: { occurrence: "upcoming.first.id" }
      requires: { client: [video-room@1] }
      fallback: { block: notice@1, props: { t: notice.video_web_only } }
```

### 2.6 Form block (derived from the manifest, layout as overlay)

```yaml
- type: block
  id: report_form
  block: form@2
  props:
    entity: report
    mode: create
    command: report.submit                       # submit = one kernel command, server validates everything again
    args: { occurrence: "params.id" }
    layout:                                      # JSON-Forms-like, but fields are manifest ids, not free JSON pointers
      - group: { t: grp.attendance }
        columns: { compact: 1, expanded: 2 }
        fields: [attendance, arrived_at, left_at]
      - group: { t: grp.notes }
        fields:
          - progress_notes
          - { field: parent_feedback, show_if: "form.attendance == 'present'" }   # linkage, presentation only
          - { field: internal_note, applies_when: { audience: coordinator } }      # a variant of the form, presentation only
          - { field: signature, widget: signature-pad, requires: { client: [signature-pad@1] },
              fallback: { widget: checkbox, label: { t: sig.confirm_text } } }
    autosave: draft                              # local draft, offline-safe (ADR 016)
```

One form per related record (ADR 033 decision 23): the form sits in a `repeat`, each row's form is saved by its own
write and says whether it is saved. No `on_success`: a save never leaves the page. The forms drawn stay where they
are until the page changes, whatever the list answers after a save; `max` counts the forms drawn.

```yaml
- type: repeat
  id: each_child
  source: children                               # a list entry of the page's data; its query returns `id`
  max: 12
  template:
    type: block
    id: child_form
    block: form@2
    props:
      entity: learner
      mode: edit
      command: learner.update
      item_title: last_name                      # the row's field that names the form
      args: { id: item.id }
      record: { query: q.learner.one, args: { id: item.id } }
      layout: [{ fields: [level, notes] }]
```

Ranked choices (a first, a second, a third of one list): `picker: { query: …, distinct_in_repeat: true }` on the
reference field. Each row's picker leaves out what the same field holds in the other rows, saved or only typed, and
never chooses the only option left by itself. It reads as many more entries as it leaves out, up to the server's
largest page. It only offers less: two people may still choose at once, so the pack declares a unique index on the
owner and the choice, and the server refuses the second. A field a rule hides gives its choice back, unless
`when_hidden: keep`; one hidden by `show_if` keeps it in an edit, as the write does. Not with `multiple`, `send` or
`create`, and refused outside a repeat.

A form that was drawn stays, also when the list no longer returns its row: nothing marks it as gone, and saving it shows
the server's refusal.

Field visibility, masking and read-only state come from the field-level policy in the API answer (ADR 004 + the
"Field-level rules" row of the architecture page). The form only lays out the fields the server sent; a field the
principal may not see is absent from both the schema and the data.

### 2.7 Dashboard tiles and calendar

```yaml
layout:
  type: columns                                   # 12-column grid
  id: dash
  gap: 4
  children:
    - { type: block, id: t_today,   block: tile@1, span: { compact: 6, expanded: 3 },
        props: { query: q.kpi.sessions_today, value: count, format: integer, route: page.today } }
    - { type: block, id: t_late,    block: tile@1, span: { compact: 6, expanded: 3 },
        props: { query: q.kpi.late_reports, value: count, threshold: { danger: "value > 0" } } }
    - { type: block, id: t_hours,   block: chart@1, span: { compact: 12, expanded: 6 },
        props: { query: q.kpi.hours_by_week, kind: bar, x: week, y: hours,
                 a11y: { summary: { t: chart.hours_summary }, table_fallback: true } } }
    - { type: block, id: cal,       block: calendar@1, span: 12,
        props:
          query: q.occurrences.range
          args: { from: "view.start", to: "view.end", org_unit: "user.prefs.site" }
          views: { compact: [agenda, day], expanded: [day, week, month], large: [week, month, resources] }
          event: { title: title, start: window.start, end: window.end, color_by: service.code }
          drag: { command: occurrence.reschedule }      # drop = command; server checks rules + policy
          create: { command: occurrence.create } }
```

One period for a dashboard (f-stats-period): `timeframe@1` sets a `relative` term on each target's own date field
(`fields`, else `field`), whatever the target's entity: count tiles, charts (every series) and records lists. The
choice is in the address under the block's id, so a link, back and reload keep it; the first choice holds until the
reader picks one (default: this month, last 3 months, this year, all time). `this_term` and `this_school_year` are
choices too, for a pack with an agency calendar (docs/filters.md); they have no period before to compare. A tile with `compare: previous` also
counts the same calendar span one period back (`back: 1`, docs/filters.md) and shows the change as an arrow and a
percentage: none when the period before counted nothing, for a counted span (`last_days`) or for all time. Such a
tile is two reads of the page's budget of figures, and it must be the target of a period (`ui.tile.compare_without_period`). A node is the target of one period at most
(`ui.timeframe.two_periods`).

```yaml
    - { type: block, id: period, block: timeframe@1,
        props: { targets: [t_new, t_sessions, by_status], field: created_at, fields: { t_sessions: starts_at } } }
    - { type: block, id: t_new, block: tile@1, props: { query: q.kpi.new_learners, value: count, compare: previous } }
```

Figures on tiles (G-PCW-11): a query of `kind: metric` reads one of the pack's declared measures (ADR 025,
`metrics.yaml`): an average, a sum, a share. Its fields are `value`, `part` and `whole` for a share or a ratio, `whole`
alone for an average or a median (the records it is taken over), and `<field>__<value>` for one category of a field
the measure may be cut by (`args: { by: ... }`). The server computes it over the records its reader may see; a share
of nothing is a dash, never 0, and a category without records is 0 where records are counted or summed. A tile names
its own `format` (`percent`; `hours` for 12.5 h; `duration` for the same number as 12 hr 30 min), and must for a share
or a ratio;
without one, two decimals at most. `caption_values` lists the figures the caption quotes, in every language; they are
written in the tile's format, `part` and `whole` as numbers. Only tiles read a measure. The query's `by` is the only
cut: a tile's own `args` narrow the records.
One query may feed several tiles: declare it in the page's `data` and give each tile its `source`. Such a tile is not the
target of a period; the `data` entry is, by its name, and every tile that reads it follows (`targets: [held]`). A block of the page may not have the same name then (`ui.timeframe.two_targets`). Tiles that read their own count or figure have a budget of their own, 12 a page
(`ui.limit.figures`), so they take nothing from the six queries of the lists.

```yaml
queries:
  q.kpi.held:  { entity: occurrence, kind: metric, metric: sessions_held_share, fields: [value, part, whole] }
  q.kpi.count: { entity: learner, kind: count, fields: [count, status__active], args: { by: status } }
# page: the captions are texts such as "{part} of {whole} sessions" and "{status__active} active"
    - { type: block, id: held, block: tile@1, props: { query: q.kpi.held, label: { t: kpi.held }, value: value,
        format: percent, caption: { t: kpi.held_of }, caption_values: [part, whole] } }
    - { type: block, id: all, block: tile@1, props: { query: q.kpi.count, label: { t: kpi.learners }, value: count,
        caption: { t: kpi.active_n }, caption_values: [status__active] } }
```

One control over a chart whose series count different entities (G-PCL-33): a filter bar, a filter panel or a period
targets the chart, and each series of another entity than the control's names, in `fields`, its own field for each
field the controls send (control field on the chart's entity: series field). The series is sent the controls' filter
with those fields renamed. Publish checks each mapped field on the series' own entity with the operators the control
sends, worked out as the renderers send them (`ui.filter.series_not_filterable`, `ui.filter.series_bad_operator`); the
mapped field holds the same kind of value: the same type, the same reference target, options that cover the control's
(`ui.filter.series_field_mismatch`, `why`: type, ref or options). It refuses a control field a mapping series
leaves out (`ui.filter.series_field_unmapped`) and a key no control of the chart sends (`ui.filter.series_field_unknown`).
A series of another entity that maps nothing is still refused (`ui.filter.target_entity_mismatch`).
A series may leave a control's field out by mapping it to null (G-PCL-34): `fields: { created_at: ~ }` for a series
whose entity has no such date (memberships store no start), so the period does not narrow it. It is a choice the
page writes, never a default: a field the series does not name is still refused. Publish checks nothing on the
series' entity for that field, the series is sent the controls' filter without its terms (an `or` holding one is left
out whole), and its legend says "(not narrowed by every filter)", to a screen reader too, under the legend of a
one-series donut (ADR 051).

```yaml
- { type: block, id: by_site, block: chart@1, props: { query: q.learners.kpis, by: site_id, counts: [
    { label: Learners },
    { label: Sessions, query: q.sessions.count, fields: { created_at: starts_at, site_id: site_id } } ] } }
- { type: block, id: site, block: filter-panel@1, props: { targets: [by_site], fields: [{ field: site_id, kind: ref, query: q.sites.list }] } }
- { type: block, id: period, block: timeframe@1, props: { targets: [by_site], field: created_at } }
```

### 2.8 Role / device variants (selection, not security)

```yaml
# packs/<pack>/ui/screens.yaml   ("blueprints": which page serves a route for whom)
format: screens/1
routes:
  route.home:
    variants:
      - { applies_when: { audience: coordinator }, page: page.planning }
      - { applies_when: { audience: tutor, platform: mobile }, page: page.my_day }
      - { page: page.my_week }                # exactly one default; must be renderable by any role
```

Targets use the closed `applies_when` vocabulary (ADR 011, lesson H10; `crates/manifest/src/targets.rs`): the
dimensions `programme`, `mode`, `platform`, `audience` (role set), `org_unit`, `period` are the kernel's, and their
values come from `packs/<pack>/targets.yaml` (listed and labelled, or a blueprint field's options). A page or node id
that spells a target value (`page.home.provider_mobile`, `list_mobile`) is refused (`config.target_in_name`): one page,
adapted by overlays.

**Precedence.** The matching variant naming the most dimensions wins, whatever the order. Two variants as specific as
each other that some context could match together (for example `{ mode: remote }` and `{ platform: web }`, or two
audiences, since a principal can hold several roles) are refused at publish (`config.ambiguous_target`) unless a
variant naming both settles the overlap (`audience: [coordinator, tutor]` for a principal holding both roles). The
server resolves a screen with `Manifest::screen(route, targets, principal_roles)`: undeclared values and a
client-supplied audience are refused (`config.unknown_target`), never ignored, since ignoring a target would serve
the widest page.

**Overlays by target** (`packs/<pack>/ui/overlays.yaml`): each sets `hidden`, `variant`, `fields` (a subset of the
node's own, in order) or `order` (every child once) on one node when its `applies_when` holds. Every property is its
own slot with the same precedence. Overlays never add a node or a field. The learners back office is the worked
example: one page, four documents for two programmes × two platforms (`crates/manifest/golden/`).

### 2.9 Actions model

```yaml
action:                       # union type; nothing else is allowed
  - command: <kernel command id>              # mutates; server = Cedar + rules + validation; returns events
    args: { <param>: <CEL over page scope> }  # type-checked against the command's input type
    confirm: { t: key } | { danger: true, t: key }
    on_success: refresh | { route: page.x, args: {...} } | { toast: { t: key } }
    presentation: button | menu | swipe | fab
  - route: <page id>          # navigation inside the app
  - link: <https url>         # external, host on tenant allow-list, opens new context
  - plugin: <plugin id>.<action>   # goes through the plugin bridge, runs as the user
```

Enabled state = `row.can[command]` (or `page.can[command]` for create), computed by the same Cedar decision the
command will use. A config can hide an allowed action; it can never enable a denied one.

A block node's own `actions` may also hold `refresh: [<node id>, ...]` (with `label` and an optional `icon`, at most
6 ids; k-list-refresh): pressing it reads the named blocks again, keeping what the reader set on them (search, filters,
sort, page), and reads nothing else. Each id must be a block of the same page whose props name a declared query
(`ui.refresh.unknown_target` otherwise). The compiler leaves out a target the principal does not get, and drops the
action when none is left, so it never reads more than a page load would. On a widget card's header, an `icon` draws it
as an icon button whose `label` names it for a screen reader. A tile over the page's own data (`source:`) names no query and
is refused as a target: a refresh never reaches the page's data. A board is read again whole (what is stored and the
names it shows) when no move waits to be saved; while one does, only its names are read again, and the moves stay.

---

## 3. Two agencies, same block library

Same blocks (`record-header`, `table`, `detail`, `form`, `tile`, `timeline`, `calendar`, `map`, `checklist`,
`plugin:*`), same core, two very different UIs.

### 3.1 Agency "Northwind Home Care" (fictional): field-first, phone-first, spacious

Carers visit homes; most use phones outdoors, often offline; coordinators use a laptop.

```yaml
# tenants/northwind-care/ui/theme.overlay.yaml
format: ui/1
set: { color.brand.primary: "#0f766e", font.size.body: 18px }
defaults: { scheme: light, density: spacious }

# tenants/northwind-care/ui/navigation.yaml
format: ui/1
id: nav.main
pattern: { compact: bottom-tabs, medium: bottom-tabs, expanded: rail, large: sidebar }
items:
  - { id: route,    label: { t: nav.my_round },  icon: route,    route: page.round }
  - { id: visit,    label: { t: nav.current },   icon: home-heart, route: page.visit.current }
  - { id: messages, label: { t: nav.messages },  icon: chat,     route: page.inbox }
  - { id: me,       label: { t: nav.me },        icon: user,     route: page.me }
  - { id: planning, label: { t: nav.planning },  icon: calendar, route: page.planning,
      requires_query: q.occurrences.range }      # coordinators only, by policy
quick_actions:
  - { command: incident.report, label: { t: action.report_incident }, presentation: fab }

# tenants/northwind-care/ui/pages/round.yaml   (carer's day)
format: ui/1
id: page.round
route: /round
data: { visits: { query: q.occurrences.mine_today } }
layout:
  type: split
  id: root
  ratio: 5/7
  at: { compact: { collapse: tabs } }            # phone: "List" and "Map" tabs instead of two panes
  primary:
    - type: block
      id: visit_list
      block: list@1                              # big cards, one visit per card
      props:
        source: visits
        item:
          title: engagement.beneficiary.display_name
          meta: [window.start, location.short]
          badge: { field: state }
        swipe:                                    # swipe actions on touch, buttons on pointer
          right: { command: occurrence.check_in, args: { id: "row.id" } }
        row_action: { route: page.visit, args: { id: "row.id" } }
  secondary:
    - type: block
      id: map
      block: map@1
      props: { source: visits, point: location.geo, label: engagement.beneficiary.display_name }
      requires: { client: [map@1] }
      fallback: { block: notice@1, props: { t: notice.map_unavailable } }

# tenants/northwind-care/ui/pages/visit.yaml   (one home visit, big targets, checklist first)
format: ui/1
id: page.visit
route: /visits/:id
layout:
  type: stack
  id: root
  children:
    - { type: block, id: hdr, block: record-header@1,
        props: { query: q.occurrence.one, args: { id: "params.id" }, title: engagement.beneficiary.display_name,
                 subtitle: [window.start, location.short] },
        actions: [ { command: occurrence.check_in, presentation: button },
                   { command: occurrence.complete, presentation: button } ] }
    - { type: block, id: care_tasks, block: checklist@1,
        props: { query: q.care_tasks.by_occurrence, args: { occurrence: "params.id" },
                 toggle: { command: care_task.mark_done } } }
    - { type: block, id: report, block: form@2,
        props: { entity: report, mode: create, command: report.submit, args: { occurrence: "params.id" },
                 layout: [ { fields: [mood, meals, medication_given, notes] },
                           { fields: [ { field: signature, widget: signature-pad } ] } ],
                 autosave: draft } }
```

### 3.2 Agency "Brightpath Learning" (fictional): office-first, desktop, dense, calendar-centred

A tutoring and training centre with planners at desks juggling rooms, tutors and groups; tutors use phones lightly.

```yaml
# tenants/brightpath/ui/theme.overlay.yaml
format: ui/1
set: { color.brand.primary: "#6d28d9", font.family.body: ["IBM Plex Sans", "system-ui", "sans-serif"] }
defaults: { scheme: light, density: compact }      # compact only applies on pointer devices; touch stays >= 44 px

# tenants/brightpath/ui/navigation.yaml
format: ui/1
id: nav.main
pattern: { compact: bottom-tabs, medium: rail, expanded: sidebar, large: sidebar }
items:
  - { id: planning,  label: { t: nav.planning },  icon: calendar, route: page.planning }
  - { id: learners,  label: { t: nav.learners },  icon: users,    route: page.learners }
  - { id: groups,    label: { t: nav.groups },    icon: layers,   route: page.cohorts }
  - { id: rooms,     label: { t: nav.rooms },     icon: door,     route: page.resources, group: setup }
  - { id: invoices,  label: { t: nav.invoices },  icon: receipt,  route: page.invoices,   group: finance }
  - { id: reports,   label: { t: nav.analytics }, icon: chart,    route: page.analytics, group: finance }
groups:
  - { id: setup,   label: { t: nav.group.setup } }
  - { id: finance, label: { t: nav.group.finance }, collapsed: true }

# tenants/brightpath/ui/pages/planning.yaml   (three panes on large screens)
format: ui/1
id: page.planning
route: /planning
layout:
  type: columns
  id: root
  children:
    - type: stack
      id: filters_col
      span: { compact: 12, expanded: 3, large: 2 }
      at: { compact: { collapse: sheet } }        # phone: filters in a bottom sheet behind a button
      children:
        - { type: block, id: filters, block: filter-panel@1,
            props: { targets: [cal, unplanned], fields: [org_unit, service, provider, resource] } }
        - { type: block, id: kpis, block: tile@1, at: { compact: { hidden: true } },
            props: { query: q.kpi.unfilled_slots, value: count, threshold: { warn: "value > 0" } } }
    - type: block
      id: cal
      block: calendar@1
      span: { compact: 12, expanded: 9, large: 7 }
      props:
        query: q.occurrences.range
        args: { from: "view.start", to: "view.end" }
        views: { compact: [agenda], expanded: [week, resources], large: [resources, week, month] }
        resources: { query: q.resources.rooms, group_by: site }
        drag: { command: occurrence.reschedule }
        create: { command: occurrence.create }
    - type: block
      id: unplanned
      block: table@2
      span: { large: 3 }
      at: { compact: { hidden: true }, medium: { hidden: true }, expanded: { hidden: true } }  # large+ only
      props:
        query: q.engagements.needing_slots
        columns: [ { field: beneficiary.display_name }, { field: service.code }, { field: hours_left, format: hours } ]
        drag_source: { drop_on: cal, command: occurrence.create, args: { engagement: "row.id" } }

# tenants/brightpath/ui/pages/learners.yaml   (dense master-detail)
format: ui/1
id: page.learners
route: /learners
preset: list-detail                              # core preset: table left, detail right, detail as page on compact
patch:                                            # overlay ops on preset node ids (ADR 011)
  - set: { node: list, props.query: q.parties.learners, props.density: compact }
  - set: { node: list, props.columns: [display_name, cohort.name, guardian.display_name, entitlement.balance_hours, tags] }
  - add: { after: detail, node: { type: block, id: progress, block: timeline@1,
                                   props: { query: q.reports.by_beneficiary, args: { party: "selection.id" } } } }
```

Same block library, but: bottom tabs vs sidebar with groups, a map + checklist + swipe-to-check-in flow vs a
three-pane drag-and-drop planner, spacious 18 px type vs compact dense tables, list-first vs calendar-first. No code.

---

## 4. Guardrails

### 4.1 Security: the UI config can never widen access

1. **No access data in UI config.** UI files cannot contain roles' permissions, Cedar, row filters or field
   visibility. `show_if` and `when` are presentation filters only; the validator forbids them from being the *only*
   barrier: every query and command referenced by a node is checked by Cedar on the server whatever the config says.
2. **Server-side pruning.** At resolution time the server removes nodes whose `query`/`command`/`route` the principal
   cannot use (Cedar decision with partial evaluation: "can this principal run q.x for *any* resource?"). Pruning
   avoids showing dead UI and avoids leaking the structure of screens meant for other roles; it is a convenience, not
   the wall.
3. **Data-level enforcement.** Queries run through the kernel door with the Cedar residual → SQL filter and RLS
   (ADR 003/004). Field-level rules strip fields from the API answer. Commands re-check policy, rules and validation.
   A block can only render what the API returned.
4. **Bindings are typed and closed.** Bindings reference query/command ids that exist in the compiled bundle; CEL
   expressions in UI config see only `params`, `row`, `form`, `view`, `selection`, `principal` (read-only attributes:
   roles, capabilities, org units), `client` and `now()`. No network, no arbitrary field paths outside the query's
   projection. Cost limits as in ADR 015.
5. **No secrets, no external code.** `vault://` only (existing rule); links https on an allow-list; assets uploaded
   and scanned; no inline HTML/JS/CSS (rich text = sanitised Markdown subset); no free styles: only token references.
6. **Property-based test, run on every publish:** for each role in the tenant and a generated set of principals, for
   every node in every resolved screen, call the bound query/command with that principal's token; the API decision must
   equal the policy decision computed independently, and the result of *removing* all `show_if`/`when` rules must not
   change any API outcome. This proves the UI config is not part of access.

### 4.2 Validation (at Studio save and at publish, compile-time in the bundle)

- **Structural:** JSON Schema for `ui/1` (generated from the Rust types, also emitted as TS via specta), node ids
  unique and immutable, only registered `block@version`, only whitelisted override keys and size classes.
- **Semantic:** every query/command/route/field/token/translation key exists; CEL type-checks against the query's
  projection; args types match; `source:` refers to a declared page data entry; tabs/variants have a default.
- **Responsive:** every page renders at all five size classes; nothing horizontal-scrolls at 320 px except blocks
  marked two-dimensional (table, calendar, map: WCAG 1.4.10 exception) and those must declare a compact variant;
  `columns` spans per class sum to ≤ 12 per row.
- **A11y lint:** every page has a title and one `h1` source; every action has an accessible label; icon-only buttons
  need labels; charts need a text summary and table fallback; colour-only meaning forbidden (`tone_map` adds an icon or
  text); density cannot go under target sizes (24 px pointer, 44 px touch); contrast of brand overrides checked against
  surfaces in all schemes; focus/reading order = tree order (no CSS reordering beyond `order` within one row; `order`
  changes emit a warning and a screen-reader order check).
- **Limits (Shopify-style hard caps):** ≤ 8 levels deep, ≤ 40 blocks per page, ≤ 6 page queries and, beside them, ≤ 12 figures
  read by tiles, ≤ 12 tabs,
  ≤ 7 bottom-tab items (5 visible), ≤ 200 rows per page fetch, screen document ≤ 32 KB gzipped.
- **Dependency graph:** the config graph (ADR 011, foundations) records UI → query → field edges, so removing a field
  shows every page that uses it and blocks the publish until fixed.

### 4.3 Versioning and migration

- `format: ui/N` on every file, with ordered migrators (ADR 011). Old configs are upgraded by codemod at load and
  rewritten on the next save.
- Blocks are versioned `name@major`. A breaking prop change = new major + a `migrate(props_vN) -> props_vN+1` function
  in Rust (Yelp CHAOS pattern), tested with recorded fixtures from all golden tenants.
- Clients declare `capabilities: [table@2, calendar@1, map@1, signature-pad@1, ...]` and the `ui` format range they
  render. The resolver down-converts (`table@2 → table@1` if a downgrader exists) or uses the node's `fallback`; nodes
  with neither are replaced by a generic "update the app" notice; a block cannot be removed from the server while
  live app versions above a usage threshold still need it (telemetry from capability headers).
- Deprecation window per block major (e.g. 2 app releases or 6 months), announced in Studio.

### 4.4 Preview and Studio

- Studio edits a **draft**, shows a **diff** against live (tree diff by node id), publishes to **staging** then live,
  one-click rollback (ADR 011).
- **Preview as:** role (generated principal with that role and a chosen scope, against sandbox data or redacted
  staging data), size class (device frames at 360, 768, 1024, 1440, 1920 and a free resize), scheme, density, locale,
  client version (to see fallbacks). The preview runs the *same resolver*, so pruning is visible.
- Editing is tree-based: outline panel + inspector with typed prop editors generated from the block's prop schema
  (Builder.io/Plasmic "registered inputs" style), drop zones only where the parent accepts that block, presets as
  starting points. No pixel canvas.
- Visual review: publish shows screenshot diffs of changed pages per size class and an axe report.

### 4.5 Contract tests

- **Block contract tests (per block, per renderer):** a fixture set of props + data → render on web (Playwright +
  axe) and React Native (React Native Testing Library + accessibility checks, plus device screenshots on a schedule);
  both renderers must expose the same accessibility tree roles/names for the same fixture.
- **Schema round-trip:** Rust types ↔ JSON Schema ↔ TS types generated in CI; a change in one without the other fails.
- **Golden tenants:** two or more synthetic tenants (like the two above, plus a "maximal" one using every block)
  rendered at all size classes on each core release; screenshot + a11y diffs (ADR 012 enforcement line).
- **Migration tests:** every migrator runs on all golden and anonymised real configs; output must validate and render
  the same accessibility tree as before (or a reviewed diff).
- **Compatibility tests:** the resolver runs against the capability sets of all supported app versions; no node may
  be dropped silently.
- **Security property test:** 4.1 point 6.

### 4.6 Plugins adding blocks safely

- A plugin block is declared in the plugin manifest (ADR 009): `block: plugin:<name>@<major>`, a **prop schema**,
  the **slots it may appear in** (like Shopify `@app` blocks: a parent must accept `plugin:*` or that exact block),
  the queries/commands it needs (declared scopes; installation consent shows them), and its renderers.
- **Three tiers, safest first:**
  1. **Composite blocks (declarative):** a plugin ships a block that is only a tree of core blocks + its own
     typed queries. Works everywhere (web + RN), no code on the client. Preferred.
  2. **Web sandboxed blocks:** custom web UI runs in a sandboxed iframe on a separate origin, with a postMessage
     bridge that exposes only `query(id, args)`, `command(id, args)`, `navigate(route)`, `theme()`; every bridge call
     runs as the user through the kernel. Tokens are passed as CSS variables; size via a resize protocol. CSP blocks
     everything else.
  3. **Native blocks:** shipped *in the app binary* from a reviewed package (e.g. the video room provider SDK), turned
     on per tenant by capability; React Native code is not downloaded at runtime from plugins (app-store rules and
     supply-chain risk). On clients without the block, the node's `fallback` applies.
- Plugin blocks must pass the same contract tests (fixtures, a11y, performance budget) before they can be published to
  a tenant; signed packages; per-block kill switch.

### 4.7 Performance and offline

- **Budgets:** screen document ≤ 32 KB gz and ≤ 40 blocks; first meaningful paint on a mid-range phone ≤ 1.5 s on a
  warm cache, ≤ 3 s cold on 4G; ≤ 6 parallel queries per page, plus ≤ 12 tile figures; JS for a block loaded lazily on web (code-split per
  block family); lists virtualised beyond 50 rows.
- **Caching:** the resolved screen document is keyed by `(bundle hash, role-set hash + scope hash, size-class family,
  capability hash, locale)` and served with a strong ETag; it changes only on publish or membership change, so clients
  revalidate cheaply (304). Data has its own cache (TanStack Query on web and RN).
- **Offline (ADR 016):** the mobile app keeps the last screen documents for the pages flagged `offline` in the
  navigation and the queries flagged `offline.sync`; commands queue as offline writes through the checked API.
  The validator refuses a page flagged offline whose queries are not syncable.
- **Size-class family:** the server sends one document per family (`phone` = compact, `tablet` = medium/expanded,
  `desktop` = large/xlarge) with `at:` overrides inside, so rotation and window resizes need no refetch.

### 4.8 One schema, React web and React Native

- One resolver, one schema, **two renderer registries** with the same prop contracts (generated TS types). Shared
  logic (bindings, CEL evaluation for presentation rules, action dispatch, data hooks) lives in a platform-neutral
  package used by both.
- Layout primitives map to flexbox on both sides (CSS flex/grid + container queries on web; Yoga flexbox + measured
  width on RN). `columns` = CSS grid on web and a flex-wrap row with computed widths on RN.
- Components: shadcn/ui (Radix) on web; a native component set on RN built on the same tokens. React Strict DOM is
  worth a spike for shared primitives, but it is still experimental, so not a dependency in v1.
- Tokens compiled from DTCG to CSS variables (web) and a typed TS theme object (RN), from one source (e.g. Style
  Dictionary or Terrazzo, both DTCG-aware).

---

## 5. Suggested next steps

1. Amend ADR 012 with: model B + presets, size classes, "config chooses, never computes access", resolver pruning,
   block versioning with migrators, plugin block tiers.
2. Add a small spike "S4 UI resolver": 6 primitives + 5 blocks (list, table, detail, form, tile) rendered on web and
   Expo from the two example tenants above; measure document size, render time, a11y tree parity, and run the
   security property test.
3. Write the `ui/1` JSON Schema from Rust types and the validator rules in 4.2 as fitness functions (ADR 014).

---

## Sources

- Airbnb, A Deep Dive into Airbnb's Server-Driven UI System: https://medium.com/airbnb-engineering/a-deep-dive-into-airbnbs-server-driven-ui-system-842244c5f5
- InfoQ, Airbnb server-driven UI: https://www.infoq.com/news/2021/07/airbnb-server-driven-ui
- InfoQ, Airbnb server-driven login (2026): https://infoq.com/news/2026/09/airbnb-server-driven-login
- Yelp, CHAOS: Yelp's unified framework for server-driven UI: https://engineeringblog.yelp.com/2024/03/chaos-yelps-unified-framework-for-server-driven-ui.html
- Yelp, CHAOS inside Yelp's SDUI framework: https://engineeringblog.yelp.com/2025/07/chaos-inside-yelps-sdui-framework.html
- Yelp, Keeping server-driven UI consistent across platforms (2026): https://engineeringblog.yelp.com/2026/04/keeping-server-driven-ui-consistent-across-platforms.html
- Android Developers Blog, Lyft and Jetpack Compose (SDUI framework, LPL design system): https://android-developers.googleblog.com/2022/10/lyft-reduced-their-code-for-ui-components-using-jetpack-compose.html
- DoorDash careers / engineering, Server Driven UI platform: https://careersatdoordash.com/?p=2898
- Thoughtworks Technology Radar, Server-driven UI: https://www.thoughtworks.com/en-gb/radar/techniques/server-driven-ui
- Microsoft, Adaptive Cards HostConfig: https://learn.microsoft.com/en-us/adaptive-cards/rendering-cards/host-config
- Microsoft, Adaptive Card renderer specification: https://learn.microsoft.com/en-us/adaptive-cards/rendering-cards/implement-a-renderer
- Adaptive Cards schema explorer (version, requires, fallback): https://adaptivecards.io/explorer
- Shopify, JSON templates: https://shopify.dev/docs/storefronts/themes/architecture/templates/json-templates
- Shopify, Section schema: https://shopify.dev/docs/storefronts/themes/architecture/sections/section-schema
- Shopify, Templates, sections and blocks best practices: https://shopify.dev/docs/storefronts/themes/best-practices/templates-sections-blocks
- JSON Forms UI schema and rules (core types): https://cdn.jsdelivr.net/npm/@jsonforms/core@3.7.0/src/models/uischema.ts
- JSON Forms rules (docs mirror): https://www.mintlify.com/eclipsesource/jsonforms/advanced/rules
- Formily: https://github.com/alibaba/formily
- Retool, Mobile layouts for classic apps: https://docs.retool.com/apps/guides/mobile-layouts
- Appsmith, Intent-driven design for mobile: https://appsmith-website-git-workflows-lp-modal-get-appsmith.vercel.app/blog/intent-driven-design-mobile
- Budibase, Screens: https://docs.budibase.com/docs/screens
- Budibase, Container (grid and flexbox modes): https://docs.budibase.com/docs/container
- Budibase, Designing for mobile: https://docs.budibase.com/docs/designing-for-mobile
- Builder.io, Custom React components / input types: https://builder.io/c/docs/custom-react-components and https://www.builder.io/c/docs/input-types
- Builder.io, SDK comparison (React Native): https://www.builder.io/c/docs/sdks
- Plasmic, Server-driven UI: https://docs.plasmic.app/learn/sdui/
- W3C DTCG, Design Tokens specification reaches first stable version: https://w3.org/community/design-tokens/2025/10/28/design-tokens-specification-reaches-first-stable-version/
- W3C DTCG, Format Module 2025.10: https://www.w3.org/community/reports/design-tokens/CG-FINAL-format-20251028/
- W3C DTCG, Resolver Module 2025.10: https://www.w3.org/community/reports/design-tokens/CG-FINAL-resolver-20251028/
- MDN, CSS container queries: https://developer.mozilla.org/en-US/docs/Web/CSS/CSS_Container_queries
- Web features explorer, Container queries (Baseline): https://web-platform-dx.github.io/web-features-explorer/features/container-queries
- Android, Use window size classes: https://developer.android.com/develop/ui/compose/layouts/adaptive/use-window-size-classes
- React Strict DOM: https://facebook.github.io/react-strict-dom
- W3C, Understanding SC 1.4.10 Reflow: https://www.w3.org/WAI/WCAG22/Understanding/reflow
- W3C, Understanding SC 2.5.8 Target Size (Minimum): https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum
- Google Research, The evolution of config-driven UI frameworks (survey): https://research.google/pubs/the-evolution-of-config-driven-ui-frameworks-a-hybrid-mlr-and-structural-artifact-analysis-of-industry-practices/

Caveats: Airbnb, Yelp 2026 and DoorDash details come from the published posts and search summaries, not a line-by-line
read; DoorDash has no primary public post naming a specific framework. The limits, budgets and size thresholds in
section 4 are proposed starting values for the spike, not measured.
