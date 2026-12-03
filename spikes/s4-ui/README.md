# S4: UI resolver spike (ADR 012)

Status: **passed** (26 Nov 2026), **revised after independent review** (8 findings fixed, see
[Review fixes](#review-fixes)). Question: can one block library give two completely differently organised
agencies, with no code, on web and Expo, while the UI config can never widen access?

Throw-away code. The compiler is TypeScript here; **production compiles in the Rust kernel** (same rules, schema
generated from the Rust types, TS contracts generated from it).

## Layout

| Folder | What it is |
|---|---|
| `schema/` | `ui/1` as zod: tokens overlay, size classes, navigation, pages (6 primitives, block props), `at:` whitelist, `show_if` CEL, actions (command / route / link / plugin), query bindings, client manifest, compiled `screen/1` types. `ui-1.schema.json` is the emitted JSON Schema. |
| `runtime/` | Platform-neutral code both renderers share: size classes, cascade, CEL (presentation only), argument bindings, formatting, mock API (mock Cedar decisions), React host (loads the document for the current size class, runs page queries, dispatches actions, renders through a registry). |
| `compiler/` | Preset + overlay patch by node id, DTCG tokens → theme per (brand, scheme, density), validator (reason codes), resolver: config → screen document per (role set, size class, client capabilities, locale). |
| `fixtures/` | Core (tokens, resolver modes, presets, block catalog, entities, i18n en/fr, client manifests), the two agencies of `docs/ui-config.md` §3 (config, mock data, mock Cedar answers), 11 broken configs. |
| `web/` | React + Vite renderer: registry of primitives/blocks, tokens as CSS variables, container queries (a table under 480 px of its own width becomes cards). |
| `native/` | Expo renderer (React Native components, same registry interface). `native/harness/` bundles it for the browser with react-native-web for headless tests; `npm run export:expo-web` builds it with Metro too. |
| `native/app/`, `native/src/shell/` | The usager app: an Expo Router shell over the same documents (role home `/`, the role's pages as tabs at `/<page>`, a record at `/<page>/<id>`; web session and hash-link bridge in `session.web.ts`). `npm run build:native -- --tenant <t>` exports it for the web with Metro into `out/native/<t>`, which the server serves under `/app/native/` (`AP_NATIVE_DIR`); `npm run test:native` runs `native/test/` against the seeded API at phone size. |
| `test/` | `unit/` (node:test): validator, security property against an independent oracle (`oracle.ts`) with an adversarial overlay and mutation checks, typed refs, overlay safety, capability fallbacks, budgets. `e2e/` (Playwright): render at 5 widths, a11y parity, 320 px reflow, old clients. `shots/`: 6 review screenshots. |

Run (Node 24): `npm install && npm test` (compile → unit → build both renderers → Playwright). Optional:
`npm run export:expo-web && EXPO_WEB=1 npm run test:e2e -- expo-export`.

## Results

| Pass criterion (docs/spikes.md S4) | Result |
|---|---|
| 6 primitives, 5 blocks | stack, grid, split, tabs, region, repeat; table (v1, v2), detail, form (v1, v2), tile, calendar, plus notice. `map@1` is catalogued but no renderer ships it, so it always takes its fallback. |
| Server compiles config → documents per role set, size class, capabilities (and locale) | 1,840 documents (2 tenants × role sets × 4 client manifests × 2 locales × routes × 5 size classes) in **585–650 ms** total over runs, **about 0.35 ms per document** (with the props schema check and the deny-by-default walk; 333–364 ms before the review fixes); validation 0.5–0.7 s per tenant, most of it the worst-case document size check over every role set × size class × client × locale. |
| Both agencies render on web and Expo at all 5 size classes | **80/80**: 8 screens × 5 widths (360, 700, 1000, 1400, 1800) × 2 renderers, no console error, size class checked, no horizontal scroll. |
| Same accessibility tree on both renderers | **24/24** screen × width pairs (360, 1000, 1400) identical between the web renderer and the Expo renderer through react-native-web (roles, names, level / selected / pressed / disabled / expanded, and since the review all visible text in reading order). The real Metro web export (`expo export`) gives the same tree too: **16/16** more pairs (`expo-export.spec.ts`). Full suite: 140/140 Playwright tests (124 + 16 against the Metro export), 24/24 unit tests. |
| 320 px reflow | **0** pages with horizontal scroll: every route of every role set of both tenants (46 combinations) on both renderers, collapsed regions opened. |
| Screen document ≤ 32 KB gzipped | max **2.2 KB** gzipped (5.8 KB raw), median 1.6–1.8 KB; max 4 blocks per document. |
| Removing all visibility rules changes no API decision | By construction the API never reads UI config (its inputs are principal, action, resource). What is tested is the compiler: every command / query / source / route / plugin reference anywhere in every document must be allowed by an **independent oracle** (hand-written action → roles table, not cedar.yaml, not `decide()`). Real configs: **1,340** documents (every role subset × route × 5 size classes × 5 client builds), rules kept and stripped, **0** violations over ~20,000 references. Adversarial overlay (every query, command and plugin wired through tables, row/empty/drag slots, `on_success`, calendars and map blocks with fallbacks, forms, tiles, repeat templates, tabs, a declared and an undeclared plugin block, screen variants and nav links to pages only some roles may open): **3,620** documents, **0** violations, rules kept (45,000 references) and stripped (880,000 references). Mutation check: with pruning off (`allow_all`) 365,000 violations, with only the top-level binding checked (`skip_prop_walk`) 6,310: the check can fail. |
| Unknown block falls back safely on an old client | Android 1.0 manifest (`table@1, detail@1, form@1, tile@1, notice@1`): 195 documents, 239 replacements (downgrade `table@2→1`, `form@2→1`; node fallback `calendar→table@1`; otherwise the "update the app" notice with `ui.block.unsupported {block}`), **0** unsupported blocks sent, renders without errors. A block the build never heard of (server newer than the negotiation) renders the registry's own safety net on both renderers. A build below the tenant minimum (iOS 0.9.2 < 1.0.0) gets `client.version_below_min {min, current, platform}` and the update screen. |
| Validator | Both agencies: 0 findings. **17/17** broken configs rejected with their reason code (12–17 added in review: `ui.plugin.no_schema`, `ui.ref.unknown_plugin`, `ui.limit.queries` counting fallback queries (12 > 6), `ui.limit.document_size` only at compact in fr, `ui.cel.client_root_not_allowed` on a container and on a nav item). The first 11: `ui.ref.unknown_query`, `ui.limit.depth` (10 > 8), `ui.limit.blocks` (41 > 40), `ui.limit.queries` (7 > 6), `ui.limit.document_size` (38,141 B gz > 32,768), `ui.override.unknown_key` (`colour`), `ui.responsive.empty_at` (compact), `ui.theme.contrast_low` + `ui.theme.unknown_token`, `ui.link.not_allowed`, `ui.ref.unknown_command`, `ui.responsive.no_compact_variant`. |

Same block library, two products: Northwind is bottom tabs on phones, a list/today split that becomes tabs, a
checklist and report form with an 18 px spacious theme; Brightpath is a sidebar with groups, a three-pane planner
(filters region that becomes a sheet on phones, room calendar, a "needs a slot" pane only at large and above),
dense master-detail from a patched core preset. No renderer code knows either agency.

What the parity tests caught: the first native build lost the disabled state of buttons (`aria-disabled` alone is not
enough on a react-native-web `Pressable`) and had no `banner` landmark; and under the real Expo page shell (`#root` is a
flex row) the app root shrank to its content, so container widths, and with them the table/cards choice, differed.
None of the three showed in a quick look at screenshots.

## Findings for ADR 012

1. **Model B holds.** Six primitives and a handful of blocks covered both agencies; nothing needed a canvas or code.
   Keep the decision.
2. **`at:` applies to the size class it names; per-class values cascade.** `docs/ui-config.md` §2.2 says overrides
   cascade upward, but its own examples (`at: { compact: { collapse: stack } }` meaning "on phones", Brightpath
   listing every class it hides) only work if `at:` is exact. The spike uses: `at:` = exact class; `span`, `views`,
   `columns` given per class = mobile-first cascade. Write this into the schema doc.
3. **Pruning needs a route probe, and "renders something" is not enough.** A nav item, row link, tile link or
   `on_success` is kept only if the target page still shows that principal something access-controlled: a binding
   it may read or a command it may run (resolved once per document, memoised). The first version kept links to
   pages that showed only a filter form (Brightpath tutors got "Planning"); the oracle caught it.
4. **`when` in screen variants is selection, not filtering.** Stripping it changes which variant is chosen (40 of 670
   screens), so the security property is "everything reachable is allowed by Cedar", not "a superset of the same
   page". The test states this explicitly.
5. **Presentation rules split into compile-time (only `principal`/`client`) and client-time (`form`, `row`, `value`).**
   Client-time rules are allowed only where a renderer evaluates them: actions and form fields. On nodes, tabs, nav
   items, screen variants and repeat templates they are a validation error (`ui.cel.client_root_not_allowed`) and the
   compiler refuses them, instead of dropping them silently as the first version did.
6. **Budgets are generous.** Real documents are ~7 % of the 32 KB cap; the cap only trips on pasted text (the broken
   fixture needed 30 blocks of 1.6 KB random labels). Per-document caching by (bundle, role set, size class, caps,
   locale) is cheap enough to precompute on publish.
7. **Containers adapt better than viewports.** The 3/12 "needs a slot" pane at 1800 px and the learners list at
   1000 px switch to cards because of their own width, with no config. On native the same rule uses `onLayout`.
8. **Access pruning is a deny-by-default walk over typed refs.** Every prop that references a command, query, page
   data source, route or plugin action is declared as such in the block's props schema (`CommandRef`, `QueryRef`,
   `SourceRef`, `RouteRef`, `PluginRef`, under their kind name; `refs.test.ts` keeps it so). The compiler first picks
   what the client can render (downgrade, fallback, notice), then checks that the block has a schema and matches it,
   then walks every ref at any depth: a denied ref removes the object holding it (action, drag slot, `on_success`),
   a denied top-level binding removes the block. Plugin blocks must declare their props in the tenant config; an
   undeclared plugin block is dropped. The first version checked a fixed list of props on the authored block only,
   so commands in fallback props and plugin actions went through.
9. **Limits are checked on the expanded tree, worst case.** The query budget counts page data plus every block query,
   fallbacks included; document size is checked over every role set (and the union) × size class × client × locale.
   The union of roles alone is not an upper bound, because screen variants pick another page per role set.
10. **Parity is testable and worth it**: one shared host and identical roles/names per component made the two trees
   equal; the test found two real accessibility bugs on native and one layout bug under the Expo page shell. Visible text is compared from the rendered page, not the accessibility snapshot: a caption is a text node on web (`<label>`) and an aria-hidden `Text` inside a labelled control on native.

## Review fixes

An independent review found 8 problems; each is fixed generically, has a check that failed before the fix, and is
logged in `docs/lessons.md` (S5, S6, S7, S19, S20, C4, C5).

| # | Finding | Fix | Check (red before the fix) |
|---|---|---|---|
| 1 | Overlay `set` could write `__proto__` | Patch paths walk own properties only, reserved segments refused (`ui.patch.forbidden_path`) | `overlay.test.ts`: 6 tests |
| 2 | Commands in fallback props never pruned | Access walk runs on the props actually sent (after downgrade/fallback) | Oracle + adversarial overlay (before the fixes: 6,080 violations on Brightpath, 1,280 on Northwind) |
| 3 | Security test compared the compiler with itself | Independent oracle, generic walk of every reference, adversarial overlay on every build and size class, mutation checks | `security.test.ts`: 7 tests; also found the link-target bug (finding 3 above) |
| 4 | Plugin actions and plugin blocks bypassed Cedar | Plugin actions are Cedar decisions; plugin blocks need a declared props schema with typed refs | Broken configs 12, 13; `refs.test.ts`; oracle (plugin refs) |
| 5 | Query limit counted only `page.data` | Counts every query ref in the expanded tree, fallbacks included | Broken config 14 |
| 6 | Size limit checked at one combination | Worst case over role set × size class × client × locale | Broken config 15 |
| 7 | Client-time `show_if` dropped on containers, tabs, nav | Rejected with a reason code where no renderer evaluates it; compiler refuses it | Broken configs 16, 17; validator test (tab, block, variant, repeat template) |
| 8 | Parity ignored text; old-client test only counted notices | Parity compares all visible text; fallback blocks carry only their own props, update notices no bindings or actions | `parity.spec.ts`, `fallback.spec.ts` |

## Stubbed or not covered

- **Cedar is mocked**: a JSON fixture of "can this principal run X for any resource" answers per role. The real
  answers come from S2's typed partial evaluation; row-level `can` flags come from the mock API (`_deny` per row).
- **Data is mocked** in the browser (the mock API runs client-side); no network data layer, no TanStack Query.
- Calendar: agenda, week and resources (rooms × days) views only; `day`/`month` fall back to agenda; drag and drop is
  not implemented (the `drag` command is pruned or kept in the document, never executed).
- Form submit calls the mock command and shows a toast; no field validation, no autosave, no field-level policy.
  The filter form does not filter. Confirm dialogs are not shown.
- No native iOS/Android build or device screenshots (by scope); the Expo renderer was tested through react-native-web
  (Vite harness) and the real Metro web export.
- Not built: Studio, plugin blocks (only the fallback path), timeline/map/checklist blocks (the agencies use table
  variants instead), offline, axe scans, dark/high-contrast screenshots (themes are compiled for all 9 mode pairs),
  chart a11y, ICU plurals.
- The JSON Schema is emitted from zod, not from Rust types.
- Plugin actions and plugin blocks are compiled and access-checked, but neither renderer draws them (a plugin block
  reaches only a test build that lists it; real builds get the update notice).
- Pages that show nothing access-controlled (a pure help page) are never linked; a real system needs a declared
  "public page" flag for them.

## Versions

Node 24.19, npm 11.17 (remote runner, Linux x64). React 19.2.3, react-dom 19.2.3, Expo SDK 57 (`expo` 57.0.34),
react-native 0.86.3, react-native-web 0.21.4, Vite 8.3.8 + @vitejs/plugin-react 6.3.0, zod 4.6.7,
@marcbachmann/cel-js 8.0.0, yaml 2.9.1, TypeScript 6.0.3, tsx 4.23.15, @playwright/test 1.64.0 (Chromium build 1248).
