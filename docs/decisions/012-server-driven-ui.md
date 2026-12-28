# 012. Server-driven UI: a block tree of layout primitives, compiled per tenant

- **Status:** accepted, revised after the UI audit and research (26 Nov 2026); **confirmed by spike S4 (26 Nov 2026)**,
  with the rules below. Detail and sources: `docs/ui-config.md`; spike results: [`spikes/s4-ui/README.md`](../../spikes/s4-ui/README.md).
- **Date:** 2026-11-26

## Context

Screens must change with config, without app-store releases, while old app versions stay in use. Two agencies
must be able to have completely differently organised UIs (navigation, page structure, positions, density) with
no code. Audits of two existing apps of this kind showed what happens otherwise: pages copied per role and per
mode, about 1,500 hand-written lines per simple entity, forms without an engine, and a half-configured layout
layer with untyped config.

## Decision

1. **Model: a block tree (model B).** A page is a tree of six layout primitives (stack, 12-column grid, split,
   tabs, region, repeat) holding registered blocks (table, detail, form, timeline, tile, calendar, map, plugin
   block…). Page templates exist only as named, versioned presets that an agency patches by node id (overlay,
   ADR 011). A free-form canvas is rejected (per-breakpoint drift, broken reading order, no native equivalent).
2. **The UI config selects, it never grants.** Blocks bind to typed query ids, buttons to kernel command ids.
   Visibility rules (CEL) can only remove. The server prunes what Cedar denies; the API stays the wall (Cedar
   residual → SQL, RLS, field stripping, checks on every command). Enabled state comes from per-row permission
   flags in the data.
3. **The server compiles, the client renders.** Each tenant's config compiles once; screen documents are cached
   per (config version, role set + scope, size class, client capabilities, locale). Layout and data travel apart.
4. **Responsive by size class and container.** Five fixed size classes on available width (< 600, 600–840,
   840–1200, 1200–1600, ≥ 1600), per-node overrides from a short whitelist (span, order, hidden, variant,
   collapse…), and blocks that adapt to their own width (a narrow table becomes cards). An `at:` override applies
   only to the size class it names, with no cascade; per-class values (`span`, `views`, `columns`) cascade mobile
   first (S4).
5. **Theme as W3C design tokens** with brand, colour-scheme and density modes; agencies override values, never
   add names. No raw colours, no custom CSS. Density never shrinks targets below 24 px (pointer) / 44 px (touch).
6. **One schema, two renderer registries** (web: React + shadcn/ui; mobile: Expo native set), shared generated
   TypeScript contracts. Each client declares what it can render; the server sends fallbacks per block.
7. **Plugin blocks in three tiers:** composed from core blocks (preferred); sandboxed iframe on web with a narrow
   bridge acting as the user; native blocks compiled into the app and enabled per tenant, never downloaded.
   Plugin blocks go only into slots that accept them.
8. **i18n from day one** (keys, ICU, per-tenant label overrides); test ids and accessibility labels derived from
   node ids.

**Added 26 Nov 2026 (configuration audit):**
- **App capability manifest** per mobile build (OS permissions, store declarations, native blocks). A module can be
  switched on for a tenant only if the builds in use declare what it needs (ADR 019). The API enforces a **minimum
  supported app version** per tenant and asks for an update.
- Tenant and programme are runtime context, never build-time constants: one binary serves every agency.
- Refusals arrive as reason codes with typed parameters (ADR 024); clients never parse message text.

**Added 26 Nov 2026 (spike S4, after independent review; lessons S5–S7, S19, S20, C4, C5 in `docs/lessons.md`):**
- **Compile-time vs client-time visibility.** Visibility rules that read only `principal` and `client` are evaluated
  by the compiler. Rules that read client state (`form`, `row`, `item`, `value`…) are allowed only on actions and
  form fields, where the renderers evaluate them. Anywhere else (nodes, blocks, tabs, nav items, screen variants,
  repeat templates) they are a validation error (`ui.cel.client_root_not_allowed`), never dropped silently.
  Screen-variant `when` is selection, not access.
- **Link-target pruning.** A route (nav item, row or tile link, `on_success`) is linked only if its page still shows
  that principal something access-controlled: a binding it may read or a command it may run. Static content alone
  does not count. Planned: a declared "public page" flag for pages with no access-controlled content (help pages).
- **Deny-by-default typed-ref walk.** Every prop that references a command, query, page data source, route or
  plugin action is declared as a typed reference in the block's props schema, under its kind name; plugin blocks
  declare their props in the tenant config, and an undeclared plugin block or unknown prop is rejected. The compiler
  picks what the client can render first (downgrade, fallback, update notice), then walks every ref of what is
  actually sent, at any depth (fallbacks, repeat templates, tabs, nav, actions) and removes what Cedar denies.
  Plugin actions are Cedar decisions like commands. So are module routes a screen posts to (`call`, e.g. the series
  edit `POST /v1/occurrences/{id}/edit`): a call is sent only when the routes manifest mounts it, the tenant declares
  it, its entity's module is on and Cedar allows it; the document then carries its method, path and input (`calls`)
  and its labels, and nothing of a call it no longer names. The spike's mock Cedar decides by call id (a `calls`
  list per role); the real decision is the route's declared action on its entity, read from the routes manifest.
  A route form previews a write (what it would make, what it would clash with: the visible clashes and only a count
  of the others) only where the routes manifest marks the route `preview: true`: a route that ignored `?dry_run=true`
  would write for real, so the flag is the manifest's, never the page's (lesson sc-1). Its reference inputs pick from
  declared queries (`sources`), pruned like any query ref and counted against the lazy query budget. That budget
  counts a query once however many pickers or inputs name it, as it does for drawer forms' sources
  (G-PCC-LAZY-PICKERS); the limit is unchanged. It bounds the lists a page may name, not its reads: a picker with
  `multiple` reads its list as the form is drawn, with its own source filter, so several on one query still send one
  read each.
- **Limits on the worst case over the expanded tree.** Every limit is computed after preset and overlay expansion,
  fallbacks included (the query budget counts page data plus every block query); document size is the worst case
  over role set (and their union) × size class × client build × locale.
- The security property is tested against an independent oracle (not the compiler's own decisions) over every
  reference in every document, with an adversarial overlay and a mutation check that must fail with pruning off.

## Alternatives considered

- Hand-built screens per client: every change ships three times; role and mode become copies.
- Fixed templates with slots only (model A): safe, but each new page structure is code.
- Free-form canvas (model C): see decision 1.

## Consequences

- Pixel-perfect bespoke screens are harder; the shell and a few core screens stay in code.
- A Studio with preview "as role / size / scheme / density / app version", draft → staging → live, tree diff
  and one-click rollback is part of the product, not an extra.

## How it is enforced or revisited

- Validation at save and publish: structure (schema generated from the Rust types), references and CEL types,
  responsive coverage incl. 320 px reflow, accessibility lint, limits (depth ≤ 8, ≤ 40 blocks, ≤ 6 queries
  and beside them ≤ 12 figures read by tiles,
  screen document ≤ 32 KB gzipped), impact analysis.
- Security property test on every publish: with all visibility rules removed, every reference in every compiled
  document is allowed by Cedar (independent oracle in tests, mutation check); the API never reads UI config.
- Contract tests: web and native renderers produce the same accessibility tree from the same fixtures; golden
  tenants (the two example agencies) with screenshot and axe diffs; block migrations tested.
- Spike S4 (UI resolver: 6 primitives, 5 blocks, web + Expo, the two example agencies) confirmed this on
  26 Nov 2026: [`spikes/s4-ui/README.md`](../../spikes/s4-ui/README.md).

**Added 26 Nov 2026 (lesson H10, branch applies-when):** route variants and overlays may also be selected by the
closed `applies_when` vocabulary of ADR 011 (`packs/<pack>/ui/screens.yaml`, `ui/pages/*.yaml`, `ui/overlays.yaml`,
resolved by `manifest::ui::Ui::resolve`). Overlays hide nodes, choose a variant, narrow or reorder fields and reorder
children; they never add a node or a field. Per (page, node, property) the most specific overlay wins; ties are
refused at publish. CEL `when` stays for rules that need an expression; a target that the vocabulary names is written
as `applies_when`, not as CEL over role or platform literals.


**Added 28 Nov 2026 (pack theme, lessons uit-1, uit-2):** a pack declares its look in `packs/<pack>/ui/theme.yaml`
(`theme/1`): values for core token names, a base and per-scheme values, never a new name. A tenant names its pack
(`pack:` in its UI config). Layers per (scheme, density): core defaults, pack base, the scheme layer (the pack's values
for that scheme, else the core resolver's), the agency overlay, density. The theme default scheme may be `auto` (the
client follows the device's light/dark preference). Contrast is checked on every compiled scheme over every
text/background pair the renderers use; renderer styles read only declared tokens (no raw colours, no fallbacks).

**Added 30 Nov 2026 (token tiers and dark pass, lessons tt-1 to tt-3):** tokens have three tiers. Reference
(`ref.*`): the raw palette, literal values, never in a compiled theme. System (`color.*`, `space.*`, ...): what
renderers read; every system colour aliases the reference palette in each scheme, and every system colour and shadow
has a dark value. Component (`pill.*`, `progress.*`): block parts aliasing system tokens. A pack or tenant changes its
look by giving a palette at the reference tier. The scheme layer above is now the core resolver's mapping with the
pack's own values for that scheme on top (a pack lists only what differs), no longer one or the other. Tones resolve
to system tokens with their own light and dark values; the contrast pairs include every tone on every surface a pill
sits on.

**Added 3 Dec 2026 (native themes, lane KN-1):** the core token file holds DTCG values only (colours with an alpha,
shadows as DTCG shadow objects, dimensions as value and unit), never a CSS string, so each renderer converts them
itself: the web to CSS (`compileTheme`, unchanged output), native to React Native values. The native renderer's
NativeWind v5 variables and react-native-paper theme are both generated from one native token set
(`spikes/s4-ui/native/src/theme`); a token the native theme cannot place or convert fails the generator. Pack and
tenant overlays may still give hex, `16px`, `rgb()` or box-shadow strings, which the native side reads too.

**Added 26 Dec 2026 (looks, lane K-DS):** a theme names its look: `classic` (the layers above, the default) or `modern`,
a complete set of values of its own (`looks.modern` in the token resolver) that takes the pack's place and reads only
the agency's `brand` (colour, second colour, font), its files and its default scheme and density. The reason: a pack
sets a hundred values of the look it was made for, so a new look laid under it would not show. The tones a look mixes
from the agency's colour are computed when the theme is built, so every renderer gets plain values, and are moved until
they pass the contrast check. The look is part of the theme file, so changing it is a theme publish. One page for all of
it: `docs/design-system.md`.

**Added 28 Dec 2026 (figures on tiles, lessons krpt-metric-tiles-1 to -3):** a query may read one of the pack's declared
measures (`kind: metric`, ADR 025); the compiler checks its id, its fields and its cuts against `metrics.yaml`. A tile's
own count or measure answers one row, so it counts against a budget of figures (12 a page), not against the six queries:
six was set for lists. A page that needs more reads one grouped count through its `data` and shares it between tiles.
