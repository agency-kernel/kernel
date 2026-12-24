# The console against the real server

`live.config.ts` runs these specs against the kernel API: the `seeded` example (a throw-away Postgres database,
`seed.json` seeded through the real routes, the worker's rounds) and the product console build behind `serve.mjs`,
which proxies `/v1` (one origin, as in production). No fixture: the product build never reads one.

```sh
eval "$(tools/cloud-test/setup.sh pg ui)"
cd spikes/s4-ui/console && npm run build
npx playwright test -c ../test/console/live.config.ts
```

The seed: one agency whose `admin.roles` is the pack default (coordinator). `admin` is a coordinator, `manager` may
only read the settings, and the server refuses `tutor`. Its steps publish twice (versions 1 and 2) and then change a
value directly (the settings version moves to 3, the live one stays 2). `agency.spec.ts` runs in order and shares
the server: the admin drafts a change (saved on the server, still there after a reload), the manager reads that draft
and is refused a publish, the admin publishes it from the review page (version 4: publishes and direct changes share
one counter) and restores version 2 (version 5); the last two publish through the API behind the page.

`fixtures.spec.ts` holds each fixture the fixtures build reads in place of a live endpoint against that endpoint's
real answer: `settings-explain` setting by setting (same fields, same kinds, no setting the server does not have),
`config-versions` as served and as `versionsFrom` reads it, each overlay value of its setting's kind. What a fixture
holds that the server does not send is listed with its reason (`FIXTURE_ONLY`), and a test fails once the server
has it, so the list cannot go stale. The Screens and Terminology pages' fixtures (`src/screens/fixtures`, lane
BO-S's) are held against `GET /v1/screen-overlays` and `/v1/screen-overlays/route.learners`, leaving out the data the
seeded agency has none of (a screen draft, translated labels and texts); a field one lacks is a known gap with its
owner (`KNOWN_GAPS`), and the test fails once it is fixed. A value the server sends as null or as an empty list fits
any kind, so it is not compared (four settings today). Fixtures of endpoints not on main (theme, modules, messages)
wait for them; `platform-tenants` and `platform-operators` wait for the operator door: their endpoints answer operator
tokens only, and the seeded server signs none yet.

Not walked yet: the operator. The seeded server signs agency tokens only (`DevAuth`), and `/v1/platform/*` takes an
operator audience from an OIDC verifier, so an agency token there gets 404 (no operator door), where a production
server answers 401. The operator walk comes once the seeded example can sign operator tokens. Not in CI yet, like
`test/live.config.ts`.
