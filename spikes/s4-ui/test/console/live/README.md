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
and may not change it; the last two publish through the API (publishes and direct changes share one counter), the
second behind the page.

Not walked yet: the operator. The seeded server signs agency tokens only (`DevAuth`), and `/v1/platform/*` takes an
operator audience from an OIDC verifier, so an agency token there gets 404 (no operator door), where a production
server answers 401. The operator walk comes once the seeded example can sign operator tokens. Not in CI yet, like
`test/live.config.ts`.
