# The console against the real server

`live.config.ts` runs these specs against the kernel API: the `seeded` example (a throw-away Postgres database,
`seed.json` seeded through the real routes, the worker's rounds) and the product console build behind `serve.mjs`,
which proxies `/v1` (one origin, as in production). No fixture: the product build never reads one.

```sh
eval "$(tools/cloud-test/setup.sh pg ui)"
cd spikes/s4-ui/console && npm run build
npx playwright test -c ../test/console/live.config.ts
```

The seed: one agency whose `admin.roles` is the pack default (manager). `admin` is a manager, `coordinator` (of
the whole network) may only read the settings, and the server refuses `tutor`. Its steps publish twice (versions 1 and 2) and then change a
value directly (the settings version moves to 3, the live one stays 2). `agency.spec.ts` runs in order and shares
the server: the admin drafts a change (saved on the server, still there after a reload), the coordinator reads that draft
and is refused a publish, the admin publishes it from the review page (version 4: publishes and direct changes share
one counter) and restores version 2 (version 5); the last two publish through the API behind the page.

`fixtures.spec.ts` holds each fixture the fixtures build reads in place of a live endpoint against that endpoint's
real answer: `settings-explain` setting by setting (same fields, same kinds, no setting the server does not have),
`config-versions` as served and as `versionsFrom` reads it, each overlay value of its setting's kind. What a fixture
holds that the server does not send is listed with its reason (`FIXTURE_ONLY`), and a test fails once the server
has it, so the list cannot go stale. The Screens and Terminology pages' fixtures (`src/screens/fixtures`, lane
BO-S's) are held against `GET /v1/screen-overlays`, `/v1/screen-overlays/route.learners` and
`/v1/filter-catalogue/learner` (`filter-cost.learner` is no answer but a table of the cost answers, one per field,
so it is held against none, as `filter-values.learner` of the values answers), leaving out the data the
seeded agency has none of (a screen draft, translated labels and texts); a field one lacks is a known gap with its
owner (`KNOWN_GAPS`), and the test fails once it is fixed. A value the server sends as null or as an empty list fits
any kind, so it is not compared (four settings today). Fixtures of endpoints not on main (theme, modules, messages)
wait for them. The nine `platform-*` fixtures are held against what the server answers its platform admin, after a
spare agency is added and suspended so the audit log holds those rows too.

The operators: seed.json asks the seeded server for its three (`operators`), so it signs a token for each and opens
`/v1/platform/*` (`asOperator` in seeded.ts). Not in CI yet, like `test/live.config.ts`.

`walk.spec.ts` walks every agency page as the admin (bo-console-e2e). Each page shows its heading and then content
or a worded state, with no fixture banner and no bare status. No call answers with a server error or a 404: a 404
would mean the console reads a route that is not on main. The pages still waiting for their endpoint are listed
(`WAITING`, each with the endpoint it names), so the walk fails when one lands until the list follows.
`platform.spec.ts` walks every platform page as each operator: each shows what the server holds, with no refusal
and no call outside `/v1/platform/`. Only the platform admin may add or suspend an agency, and it adds one for real.
The agency admin's token walks the same pages and is refused (401) on each, in words, with nothing listed.
