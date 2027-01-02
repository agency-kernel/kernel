# Design system

One source of design values for the web app, the phone app and the console: `spikes/s4-ui/fixtures/core/`
(`tokens.core.tokens.json` names every value, `tokens.resolver.json` holds the schemes, densities and looks).
**Never write a colour or a size in a page or a block**: use a token. Missing one? Add it to the core file, with today's
value as its default. Pages never change for a new look.

`spikes/s4-ui/test/design-values.json` counts what each file of web, native and console still writes by hand. A count
only goes down: a file above its line, or a new file with any, fails the unit tests in CI. After replacing some:
`npx tsx scripts/design-values.ts --write` in `spikes/s4-ui`. It never raises a line: when a file is moved or split, move
its numbers to the new names by hand, with the same total.

## Token groups

| Group | What | Read by |
|---|---|---|
| `ref.*` | The raw palette. Only packs, agencies and looks set it | other tokens, never a renderer |
| `color.*` | Colours by role: `surface`, `text`, `brand`, `status`, `category`, `link`, `focus` | every block |
| `font.*`, `space.*`, `radius.*`, `shadow.*`, `border.*`, `control.*` | Text sizes and weights, spacing, corners, shadows, control heights | every block |
| `motion.*` | How long a change takes. Not read when the device asks for less motion | the web's buttons, links, rows and filter sheet |
| `state.*` | What any control draws over itself under the pointer (`hover`), while pressed (`pressed`), and the ring while its action runs (`busy`) | buttons, tabs, menu entries and choices on web; buttons, tabs and segmented fields on native |
| `choice.*`, `dialog.*`, `drawer.*`, `menu.*` | One of a few side by side; a question over the page; a side panel; a list under a control | those parts |
| `layout.controls` | Where the shell's own controls stand (search, bell, modes, account, quick actions): `bar`, over the page, or `side`, in the side menu, so the title comes first on every page. A phone keeps its bar | the shell |
| `list.*` | How a list is drawn: its row actions side by side or in one menu (`actions`), header and name staying in sight (`frame`) | lists of records on web |
| `pageHeader.*` | A page's own header: a card in classic, flat in Modern | `page-header@1` on web |
| `sheet`, `sidebar`, `nav`, `tab`, `table`, `button`, `iconButton`, `tile`, `card`, `panel`, `field`, `pill`, `progress`, `heading`, `section` | One part of a block; each follows a role above unless a look sets it | that block |

Web reads them as CSS variables (`--color-text-muted`); the console has the same variables on its page, and its own styles
move to them in a later step. Native reads them through `useT()` or NativeWind. A colour that carries text
names what it must stay readable on (`org.s4.contrast`); the build refuses less than 4.5:1.

## Two looks

- `classic` (the default): core values, then the pack's `ui/theme.yaml`, then the agency's `theme.overlay.yaml`.
- `modern`: a complete look of its own (`looks.modern` in the resolver). It reads **only** the lines below; every other
  value of the pack and the agency stays in its file, ready for `classic`, and is not drawn.

```yaml
look: modern          # in the pack's theme or the agency's; the agency's word wins
brand:
  color: "#b4441f"    # the agency's colour
  second: "#0f766e"   # optional: secondary buttons; without it, the first colour
  font: Brand Sans    # optional: a family under assets.fonts; the look's own font draws while its file is missing
assets: { logo: ... } # logo, favicon and font files, as in classic
defaults: { scheme: auto, density: comfortable }   # light or dark, and the density, stay the agency's choice
```

The look mixes its frame, soft fills, text on colour and dark mode from `brand.color` when the theme is built
(`compiler/src/look.ts`), and moves a mix until it is readable: a pale colour is drawn darker, never refused. The phone app
ships the Modern font too (`native/assets/fonts`, Open Font License, one file per weight). On a device an agency's own
`brand.font` has no file in the app, so the look's font is drawn instead. A new look is a new entry under `looks`, a name
in `Look` (`schema/src/theme.ts`), and its font in `native/app.json`.

## The gallery

`npm run gallery` in `spikes/s4-ui` (optional: `-- "#0f766e"`, an agency's colour) serves every block and control in both
looks, light and dark: http://localhost:47320. Its pages are in `spikes/s4-ui/gallery/`. A new block goes on one of them, or
the unit tests fail; `test/e2e/gallery.spec.ts` then compares the looks: every control of one is in the other.

## Which block for what

| For | Use |
|---|---|
| A page's title, back link and main actions | `page-header` |
| A list of records | `table` (cards on a phone), with `filter-panel` and `bulk-bar` |
| One record | `detail`; more of a row, opened under it: `row_detail` of a `table` |
| Entering data | `form`, with sections; a field's `picker` chooses a record; `chooser` one of a few |
| A figure | `tile`; a trend or a split: `chart` |
| Switching between a few views | `tabs`; one of a few answers in a form: a field with `widget: segmented`; days, weeks, months: `timeframe` |
| Asking before something that cannot be undone | `confirm` on the action, not a block |
| Nothing to show, loading, an error | the block's own state, never a text written in a page |
