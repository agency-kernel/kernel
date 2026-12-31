# 030. Tenant screen overlays: texts, show/hide and order

- **Status:** accepted (decisions 1-9 landed with bo-screen-texts and bo-screen-overlays, decision 10 with bo-screen-terminology, decision 11 with kresp/overlay-ids and k-overlay-in-apps;
  amended 2026-12-22: decision 2 lets a node entry say who it is for)
- **Date:** 2026-12-21
- **Amended by:** [ADR 039](039-agency-filters.md) (proposed): an agency may add filters, and a filter may name roles and devices;
  [ADR 033](033-form-rules.md) decision 18 (proposed): an agency's rule may hide a place or a screen for a role

## Context

A tenant admin must be able to adapt the pack's screens without a pack change: rename a label, a button, a column,
a menu item or an empty-state text per language (level 1, texts), and hide a field or a column, reorder form fields,
table columns and menu items, and choose a list's default columns (level 2, show/hide/order). Moving blocks and
changing a page's layout (level 3) and new pages (pack work) are out of scope.

What exists: a pack declares its screens as pages of nodes with ids (`packs/<pack>/ui/pages/*.yaml`, read by
`manifest::ui`), routes that pick a page (`ui/screens.yaml`) and pack overlays by target (`ui/overlays.yaml`,
ADR 011, 012: hide a node, choose a variant, narrow or reorder fields, reorder children; never add). Texts are i18n
keys of the pack (`packs/<pack>/i18n/<lang>.yaml`), resolved by `Manifest::label_in` for `/v1/meta` and by the UI
compiler for screen documents. Tenant settings are typed values of declared keys (ADR 024); their draft, publish
and history are being built (ADR 029 item 6, bo-config-drafts) and have not landed.

The risk is the usual one for UI config: a customisation that shows what the role may not see, a create form whose
required field was hidden (every create is refused), and a pack upgrade that breaks every tenant who customised it.

## Decision

1. **One overlay document per tenant, two stages.** The tenant's screen customisation is one JSON document
   (`screen-overlays/1`) stored in a kernel tenant table `ui_overlays` (internal, forced RLS like every tenant
   table): one row per tenant holding the `draft` document, the `live` document and a `version` (optimistic check,
   one more on every save and publish). Save replaces the draft with the version it was read at (stale: refused,
   never merged); publish copies the checked draft to live in one transaction with a reason, written to the trail
   (entity `ui_overlay`). Only `live` is ever applied to what users see; `draft` is applied only to an admin's
   preview. Reset to pack is per change: the console removes that entry from the draft and saves it. When
   bo-config-drafts lands, the document becomes one section of the tenant config draft (same publish, same versions
   and audit table, ADR 029 items 4 and 6) and the table's rows migrate into it; the document format does not change.
2. **Format.** Everything is addressed by immutable ids (ADR 011), never by position or label:
   ```yaml
   format: screen-overlays/1
   labels:                       # level 1: i18n key -> text, per language the pack has
     fr: { field.learner.first_name: "Prénom de l'élève", route.learners: "Élèves" }
   nodes:                        # level 2: per (page, node id)
     - { page: page.learners, node: detail, hidden: true }
     - { page: page.learners, node: list, hide_fields: [group_id], field_order: [last_name, first_name] }
     - { page: page.learners, node: root, child_order: [list, filters] }
   menu: { order: [route.sessions, route.learners], hidden: [route.reports] }
   ```
   `hide_fields` hides fields of a node (a table's default columns are its fields minus these); `field_order` and
   `child_order` are partial orders: the ids listed come first in that order, every other one follows in the pack's
   order, so a field or node a pack upgrade adds is shown, in the pack's place, without the tenant doing anything.
   `menu` orders and hides routes in the menu; hiding a menu item is presentation, the route stays reachable to
   whoever may open it.
   A node entry may say who it is for with ADR 011's `applies_when`: `audience` (roles), `mode`, `programme`,
   `platform` and `kind`, with values the pack declares; without one it is for everyone. A node has at most one entry
   per target. The rules are those of the pack's overlays: per property (`hidden`, `hide_fields`, `field_order`,
   `child_order`) the matching entry naming the most conditions answers, a property an entry leaves out is not set by
   it, and one it sets to `false` or `[]` lifts the tenant's own general change for that target:
   ```yaml
     - { page: page.learners, node: detail, hide_fields: [level] }
     - { page: page.learners, node: detail, applies_when: { audience: tutor, platform: mobile }, hidden: true }
     - { page: page.learners, node: detail, applies_when: { programme: mentoring }, hide_fields: [] }
   ```
   It is applied after the pack's targeted overlays, by the same `narrow`: lifting a change gives back what the pack
   and Cedar show that reader, never more (decision 4). The audience is the reader's own roles, set by the kernel;
   the other dimensions are what the app says about its screen, as for the pack's overlays, so a target presents and
   never protects. An org unit or a period cannot be named: they are records, not kinds of readers. Labels, the
   glossary and the menu's entries here stay for everyone. An agency's own form rule may also drop a node or a whole
   screen for a role (ADR 033 decision 18): the screen's menu entry goes with it, and opening it says that it is not
   shown to that role. It is a drop of its own that no entry of this document lifts.
3. **Which texts.** A label override names a key the pack declares in its English file (`i18n/en.yaml`), in a
   language the pack has a file for; other keys are refused (`ui.overlay.unknown_label`). The server answers the
   override wherever it resolves that key for the tenant: `/v1/meta` (field, option, state and command labels) and the
   screens payload below, falling back to the pack's text per RFC 4647 like `label_in`. A secret or reason text is not
   a label: `reason.*` keys stay the pack's (refusal texts are not customised at level 1). An override is plain text:
   never markup, never ICU or `{placeholder}` syntax a renderer evaluates; it is answered and shown exactly as
   written. Labels become per tenant, so every cache of what carries them (`/v1/meta`, the screens payload, the
   per-tenant compiled documents of ADR 012 item 3) is keyed by tenant and overlay version; none exists today, and
   the first one added keeps that key.
4. **The UI never widens access.** The screen a principal gets is built in this order, on the server, in one
   function of `crates/kernel/src/ui_overlays`: the pack page for the route and its targets (`Manifest::screen`, the
   audience from the principal's roles), then the fields the principal can never read removed (an internal field,
   ADR 004 masks, where Cedar's `view_internal` residual is `Never`; a page whose entity the principal cannot `view`
   at all is not answered), then the tenant's live overlay applied by `narrow`, which can only drop nodes and fields
   and permute what is left: its result's fields are a subset of its input's for every node, in some order, and its
   nodes a subset of its input's. A field or node the overlay names that is not in its input is ignored, so an
   overlay naming a field Cedar hides cannot bring it back. The API stays the wall: the data a block reads is masked
   by the kernel whatever the screen says (ADR 012 decision 2). Test: an overlay that lists an internal field in
   `field_order` for a role without `view_internal` gets a screen without it, and the mutation that lets `narrow`
   take the overlay's list instead of filtering its input must fail that test.
5. **Required fields stay.** A field the entity requires on create (not nullable, no default, not `id`, not the
   lifecycle field: the same rule as `/v1/meta`'s `required`), or one a command requires (`requires`, or the fields of
   any `requires_when` entry, whatever the record holds: a command refuses a record without them), is required here:
   a screen answer marks it `required` and it cannot be hidden from a `form` node: publish refuses it
   (`ui.overlay.required_hidden`), and `narrow` keeps such a field in a form even if a stored overlay hides it (a pack
   upgrade can make a field required after the overlay was published). Hiding a whole form node is allowed: it hides
   the action, it does not make its records invalid.

   **A field a form rule can require stays too**, the pack's rule or the agency's (ADR 033), whatever its condition
   says (the literal `false` aside): else a form is refused for a question nobody sees. The rule wins, whichever of
   the two was published first. `narrow` keeps the field in a form for every reader whose own rule (the one that
   answers for their roles) can require it, under a targeted entry too; the rule's `visible` still hides it when it
   says so, and it is then not required. Publishing an overlay is refused (`ui.overlay.required_hidden`) where that
   holds for every reader the entry is for, by the roles that both name; where it holds for some of them, publish
   warns: they keep the field, the others lose it. It is checked against the rules live after that publish, those
   published with it included. A rule published after the overlay is not refused: its check names the entries that no
   longer hide the field (ADR 033 decision 19). These fields are kept in a form and no more: the "kept fields" of ADR
   033 decisions 15 and 17 are the two kinds above, so a field with a `required` rule may have a `visible` one.
6. **Checks at save and publish.** Save checks the format (unknown members refused, `ui.overlay.format`) and the size;
   publish runs every check on the draft and refuses the whole publish with every refusal gathered (ADR 024 reasons):
   - size: the document's JSON is at most 64 KiB, at most 500 node entries and 2,000 label overrides
     (`ui.overlay.too_large`); declared config keys `screens.overlay_max_bytes`, `screens.overlay_max_nodes` and
     `screens.overlay_max_labels` (H11: a limit is a key with its min and max, never a literal);
   - each label at most 120 characters (`screens.label_max_length`) and not empty, no control characters
     (`ui.overlay.label_length`);
   - each page, node, field and route id exists in the pack (`ui.overlay.unknown_id`), each id once per list;
   - an entry's target names a dimension above and a declared value (`ui.overlay.unknown_id`, its path); two entries
     a same reader could match, naming as many conditions, may not set a property differently
     (`ui.overlay.ambiguous`, the check of the pack's overlays);
   - no required field hidden from a form (decision 5); the page root cannot be hidden.
7. **Pack upgrades report stale ids, never fail.** An id the live document names that the current pack no longer has
   (a removed field, node, page, route, target value or label key) is skipped when the overlay is applied, and listed with its path
   in `stale` by the admin read of the overlay (`GET /v1/screen-overlays`): the console shows it beside "reset". The
   next publish refuses a draft that still names it (decision 6), so the admin clears it once, on their own time.
8. **Routes.** Every route is declared in `routes.yaml` (block `# bo-screens`):
   - admin (kernel resource `Settings`, the same principals as `/v1/settings`: `view` to read, `edit` and a tenant-wide
     admin to write): `GET /v1/screen-overlays` (draft, live, version, stale, the screens with a draft badge),
     `GET /v1/screen-overlays/{route}` (the screen's elements: each node and field with its label key, the pack's text
     and the override per language, hidden and required flags; and a preview of the page with the draft applied, for a
     chosen role set and platform), `PUT /v1/screen-overlays/draft`, `POST /v1/screen-overlays/publish`;
   - every reader: `GET /v1/screens/{entity}?route=…&platform=…` (generic edge, `view` on the entity): the page the
     caller gets, built as in decision 4, with its labels resolved in `?locale=`.
   The preview for another role set resolves the pack's audience overlays for that role set and the draft; it cannot
   evaluate Cedar for a principal who is not the caller, so internal fields are shown flagged `internal` instead of
   removed. It shows structure, never data: field names, their labels and flags, never a field value, a sample row or
   a `reason.*` text.
9. **The renderer.** The server-built screen (decision 8) and `/v1/meta` carry the tenant's overlay, so a renderer
   that reads them needs no change. The web app's compiled screen documents (spikes/s4-ui) resolve their texts and
   fields at build time; until they read the screens payload or a strings call at start, they do not show tenant
   overlays. That adoption is a change in the renderer, owned by its lane, and is routed as a gap, not built here.
10. **Terminology (glossary).** A pack names the words a tenant may rename in `pack.yaml` (`terms: [learner,
   tutor]`), with each word's pack text per language as `term.<id>.one` and `term.<id>.other` in its i18n files
   (both required in English, checked at load). A tenant cannot add a term. The tenant's glossary is a member of the
   same overlay document, so it is drafted, previewed, published and reset (per term) like every other change:
   ```yaml
   terms:
     learner: { uses: [back_office, app], words: { fr: { one: "apprenant", other: "apprenants" } } }
   ```
   `uses` names the surfaces the replacement applies to: `back_office` (`/v1/meta` and the console), `app` (the
   screens payload of decision 8), `onboarding` and `messages`. A label resolves in this order: a per-screen override
   of decision 3 wins and is shown as written; else the pack's text, in which every whole-word occurrence of the
   term's pack `other` then `one` text (in that language, matched as written, with a leading capital or in capitals)
   is replaced by the glossary's in the same case. A word boundary is any character that is not a letter or a digit;
   replacement is plain text, never markup. `reason.*` texts stay the pack's, as in decision 3. Save and publish
   refuse a term the pack does not declare (`ui.overlay.unknown_term`), a surface not in that list or an empty
   word (`ui.overlay.format`), a language the pack has no file for, and a word over `screens.label_max_length` or with
   a control character. The glossary is in the overlay document, so decision 3's cache key (tenant and overlay
   version) already changes when a term does.
   Agreement around the word (articles, gender) is not rewritten: a text that reads wrong after the replacement gets a
   per-screen override. The onboarding pages and message templates are rendered by other lanes; reading the glossary
   there is their change, routed as gaps.
11. **The apps apply the live changes (amends decision 9).** The web app, the phone web app and native compile their
   pages from the tenant's pages folder, not from the pack's `ui/pages`, so they cannot take decision 8's built page
   as it is. They read the live changes instead and apply them over their own page, with the same rule as `narrow`:
   - **One set of ids.** The pack's `ui/pages` ids are the authority (the console lists them, the overlay names
     them). An app page for a route has the pack page's id, and the node that shows a pack node's element has that
     node's id. An app node may hold more than its pack node (columns, form groups); a pack node's fields are fields
     of the app node (table columns, form fields, detail fields, filter fields). An entry naming an id the app page
     lacks is skipped, as a stale id is (decision 7). `test/unit/overlay-ids.test.ts` (CI, s4-checks) checks every
     pack page against the app pages of each tenant of that pack: the page is there (or listed as left out, with
     the reason), each pack node id is a node of it, and each pack node's fields are shown by that node. Today's
     gaps are listed there and may only shrink.
   - **The reader route.** `GET /v1/screens/{entity}/live?locale=` (`view` on the entity, like
     `/v1/screens/{entity}`) answers the overlay's `version`, the live node entries of the pack's pages of that
     entity, the texts of those pages' keys the tenant changed (override, else glossary, surface `app`) in the
     locale, and the menu by page (each route's default page; order and hidden only: the pack names no text for a menu item).
     The body is what decision 4 builds for the caller: a field the caller can never read (`view_internal` is
     `Never`) is taken out of every entry and none of its texts (label, option labels) is answered. A field a form
     keeps (decision 5) is taken out of a form node's `hide_fields`, so an app that applies the answer keeps it as the
     built screen does, even under a hide stored before a pack upgrade made it kept. A caller without
     `view` on the entity gets the answer of an unknown entity. The menu is the tenant's, the same whichever entity
     is asked, and names only routes the caller may open (module on, `view` on the route page's entity); hiding a
     route stays presentation, the route and the API keep their own checks. Only `live` is answered, never the draft
     or whether one exists. It holds ids and texts, never a record value. An entry for a target (decision 2) is
     answered only to its readers: the server settles the entries of a node for the caller's own roles and the
     targets the app names in the query, as `/v1/screens/{entity}` does, and answers one entry per node without
     `applies_when`. An app that names no target gets what is for everyone and for its reader's roles.
   - **Applying.** At start the app reads the route once per entity its page's queries read, kept with the API of
     that principal (tenant, token, roles, locale): a second sign-in in the same browser starts with nothing cached,
     and shows the page only once the read is answered: hidden nodes go (never the root), `hide_fields` drop
     columns and fields, `field_order` and `child_order` are partial orders, the texts replace the document's
     strings, the menu is ordered and hidden. Only drop and reorder: a field or node the app page lacks is never
     added. A field a create requires (`/v1/meta`'s `required`) stays in a form whatever the entry says. A failed read
     shows the page as compiled. One function in the runtime (`applyOverlay`) serves web, phone web and native.
   - The API stays the wall: the app's data is masked by the kernel whatever the page shows (decision 4).
12. **Help texts per audience.** Where people get help is two declared config keys and one pack label per audience:
   - `help.link` (a `text` key with `format: https`) and `help.phone` (`format: phone`), scopes platform, pack and
     tenant, edited and published like every setting (a draft never shows). A text key may name a core format
     (`manifest::FORMATS`, the field formats' list); the empty text always fits and means "not set".
     Both take groups on `mode` (ADR 011): a group on the remote mode gives it a page or number of its own
     (PERM-0349), and the app says which mode the person is in (`GET /v1/help?mode=`). A message that gives the page
     (`settings:` of an automation) reads the common one.
   - `help.text.<audience>`: one pack label per audience value of the pack's targets (checked at load: a suffix
     that names no declared audience is refused). A label key names the audience because labels have no
     `applies_when`; the set is closed by the audience vocabulary, which H10 is about. The tenant rewords them per
     language with this ADR's overrides, the same draft and publish as any text. `GET /v1/screen-overlays` lists
     them under `help` (audience, key, its name `target.audience.<audience>`, the pack's text per language) for the
     console's Help page (Look & words), which saves each change to the overlay draft.
   - `GET /v1/help?locale=`: Cedar `view` on the kernel entity `Help` (attribute the tenant; the pack's policy lets
     every member read it and forbids the system principals). It answers the published `link` and `phone` and, under
     `texts`, the live text of each audience the caller holds as a role, in the locale. Never a draft, never the text
     of an audience the caller does not hold. It reads no record.
   - The apps: a navigation item of `kind: help` (it keeps an `href`, required) opens the web shell's help panel,
     which shows what `GET /v1/help` answers (the caller's own texts, a `tel:` link to the phone, the help page). The
     compiler marks it `help` for the web only; a client without the panel follows the link.

13. **Public pages' texts.** The pages people see before they sign in have their words as core labels, one file per
   language (`packs/core/i18n/public.<lang>.yaml`), keys `public.<page>.<part>`: the pages are `join` (an invitation
   opened), `accepted` (just joined), `link_expired` (an old or used invitation), `password_reset` (before the
   identity provider's reset), `maintenance` (the platform team's switch) and `space_closed` (a paused tenant); the parts
   are `title`, `text` and, on `join`, `accepted` and `password_reset`, `button`. The kernel lists them
   (`ui_overlays::PUBLIC_PAGES`, in the console's order), and a test holds the list and the files to each other:
   every part in English and in a French of its own, no `public.` label outside the list. The tenant rewords them
   per language with decision 3's overrides, the same draft and publish; `GET /v1/screen-overlays` lists them under
   `public` (page, then each part's key and the pack's text per language) for the console's Public pages tab (Look &
   words). Only the words change: when a page shows, its links, how long a link works and its checks are the
   kernel's and the identity provider's. Showing these pages to a person who is not signed in, the two switches and
   the identity provider's own words are separate rows.

## Alternatives considered

- **Overlays as declared config keys** (one `ui.*` key holding the document): the registry's types are scalar and
  list values with ranges; a document of ids needs its own checks against the pack, and the settings page would show a
  JSON blob. It folds into the config draft as its own section instead (decision 1).
- **A copy of the pack's pages per tenant**: every pack upgrade would need a merge (ADR 011).
- **Applying overlays in the renderer only**: every renderer (web, native, console preview) would reimplement
  `narrow` and its access rule; the server applies it once and the oracle tests one place.
- **Term placeholders in pack texts** (`{term:learner}` in every text naming the word): exact agreement, but every
  pack text and every renderer would change, and a tenant could not rename a word the pack author did not mark.
  Whole-word replacement of declared terms needs no pack text change; leftovers get a per-screen override.
- **Full field lists instead of hide and partial order**: a field a pack upgrade adds would be hidden for every
  tenant who customised that node.

## Consequences

- A kernel tenant table and its migration (`NEXT_ui_overlays.sql`); the tenant schema copy is regenerated.
- `/v1/meta` labels become per tenant (the override for that tenant's key), still in `?locale=`.
- Until bo-config-drafts lands, screens have their own draft and publish; afterwards one publish covers settings,
  theme, messages and screens.

## How it is enforced or revisited

- Tests: a role without `view_internal` gets no internal field whatever the overlay lists (with its mutation entry
  in `tests/mutations.d/bos.yaml`); a required field hidden from a form is refused at publish and kept by `narrow`;
  an entry for a role reaches that role whatever the request says, and no other;
  every check of decision 6 has a refusal test; a stale id is reported and skipped, never an error; a stale save is
  refused; another tenant's overlay is never read or applied (RLS, scope probe); a role without `Settings` edit
  cannot save or publish (generated route probes); an override holding markup or braces is answered literally and
  another tenant reads the pack's text; the admin preview holds no record value; a glossary word replaces whole words
  only, on the surfaces its uses name, and a per-screen override still wins over it.
- Help (decision 12): `crates/server/tests/help.rs`: a person reads their own audience's text only, a drafted link or
  phone never shows, a tenant's wording shows to that audience once published, a bad link or phone is refused, another
  tenant reads its own help, and a system principal has none (mutations `bos-help-*`).
- Revisit when level 3 (moving blocks, layout) is planned: it needs the node patches of ADR 012 decision 1 at tenant
  level and their own limits.
