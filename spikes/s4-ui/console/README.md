# Console (super-admin and tenant config pages)

The platform operator's console and the tenant admin's config pages, built from the owner's design (planning:
back-office console, 21 Dec). A workspace of the S4 UI spike; it imports the renderer (`@s4/runtime`) and never
edits it, and moves with it when the renderer leaves `spikes/`.

```sh
npm -w @s4/console run dev        # fixtures build on the dev server
npm -w @s4/console test           # typecheck, both builds, browser tests (spikes/s4-ui/test/console)
```

- **Two builds.** The product build reads each page's real endpoint; a page whose endpoint has not landed shows
  "not connected", never invented numbers. `--mode fixtures` reads `fixtures/*.json` (each file has its planned
  endpoint's shape) under a visible banner; the product build compiles the fixtures out.
- **Endpoints.** `src/source.ts` `RESOURCES`: path, fixture, and `live` (true once the endpoint is on kernel main).
- **Sign-in.** The existing identity flow: the token arrives in the fragment and stays in the tab's sessionStorage
  (`takeToken`, `signOut` from `@s4/runtime/host`).
- **Two consoles** (`src/routes.ts`). An agency's own console at `#/agency/<agency>/<page>`, the platform team's at
  `#/platform/<page>`, and an agency opened by the platform team at `#/platform/agencies/<agency>/<page>` (under a
  banner naming it). The bare address opens the sign-in's `?tenant=` agency, else the platform console. Old
  addresses (`#/tenant/<id>/<page>`, the earlier platform pages) are replaced in place. Link to an agency's page with
  `agencyHash()`, which keeps the platform team's view. The menus decide nothing: the server checks every call.
- **Strings.** `src/i18n/en.json` and `fr.json`, same keys, sorted (a test checks both).
- **No pack names** (rules H1, H6): `test/unit/fitness.test.ts` scans this folder like the renderer. The one binding to
  a pack is the shared lists' (`src/screens/lists-api.ts`: entities, table, states, commands), debt H4 until a pack
  declares which entity holds its shared lists.
