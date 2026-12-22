# Demo machine

Runs the platform on one machine for a live demo, with nothing reaching the internet: a seeded API, a page showing the
mail and SMS the platform "sent", fake video rooms that mark presence, a one-command reset and an offline check.
Generic: everything shown comes from the seed specs you pass.

| File | What |
|---|---|
| `demo.sh` | `reset [spec.json...]`: fresh database, seed, start the API and the pages, warm up. `stop`, `status`. |
| `pages.py` | The local pages (standard library Python): `/messages`, `/video`, `/video/join`, and the outbox pump. |
| `join.py` | The fake join page a session's join action lands on (`/join`), on `127.0.0.1:8092`. |
| `offline.sh` | Watches the running demo's connections; `--self-test` shows it catches an outside one. |
| `tls.sh` | HTTPS for the demo's phones: a Caddy proxy with a local mkcert certificate in front of the API (see "Phones"). |
| `LAPTOP.md` | The demo laptop: option B chosen (a prebuilt bundle), how to build and fetch it, and the measured comparison. |
| `BUNDLE.md` | The README of the laptop bundle `.github/workflows/demo-binary.yml` builds (testkit, demo only): what is in it and how to run it. |

## One command

```sh
tools/demo/demo.sh reset                                   # the planning cut and the session reports
tools/demo/demo.sh reset path/to/a.json path/to/b.json     # your own seed specs
```

It needs a Postgres server and a superuser URL (`DEMO_DB`, default `KERNEL_TEST_DB`, else
`postgres://localhost/postgres`), `psql`, `curl` and `python3`. It builds the server's `seeded` example with cargo,
or uses a prebuilt one (`DEMO_BIN`). Each reset:

1. stops the previous run and drops the database it created;
2. starts the seeded API: a new throw-away database, migrated, the specs seeded through the real routes
   (`crates/server/tests/seed/mod.rs` describes the spec format), the API on `127.0.0.1:8090`;
3. warms up with one read per seeded member, then starts the pages on `127.0.0.1:8091`.

Every member's token and every key's id land in `target/demo/seeded.json`; logs are in `target/demo/*.log`.

## The web app

```sh
DEMO_APP_TENANT=<tenant> tools/demo/demo.sh reset                                  # a tenant of spikes/s4-ui's fixtures
DEMO_APP_TENANTS=<pack>/ui/tenants DEMO_APP_TENANT=<tenant> tools/demo/demo.sh reset <pack seed specs>
```

With `DEMO_APP_TENANT`, each reset first builds that tenant's web app (`npm run build:app` in `spikes/s4-ui`, about
5 s), and only then stops and restarts the API with `AP_UI_DIR` naming the build: the server reads that directory once,
at start-up, so a rebuilt app is served only after a restart. A build that fails stops the reset before anything is
stopped, so the running demo keeps running. The app is at `http://127.0.0.1:8090/app/`. The renderer's dependencies
must be installed once, online: `(cd spikes/s4-ui && npm ci)`. Without `DEMO_APP_TENANT`, an `AP_UI_DIR` already set
(the laptop bundle's prebuilt `app/`, BUNDLE.md) is served as it is. A pack's own run script can call this reset with its
UI configs and seed specs, as in the second line.

## The pages

- **Messages** (`http://127.0.0.1:8091/messages`): every mail and SMS the capture channels took instead of sending,
  per tenant, newest first, refreshed every 3 s. The seeded API runs no worker, so the pages run due timers and send
  queued messages every `DEMO_PUMP` seconds (5), as the worker role would; the page also has a button for it.
- **Video** (`/video`): each tenant's sessions with a join link per participant. The link opens a fake video room
  (`/video/join`); its Join button marks presence through the provider webhook the platform already normalises
  (`POST /test/webhooks/joined`). A refusal (not a participant, session closed) shows its reason code.
- **Join** (`join.py`, `http://127.0.0.1:8092/join`): where the app's join action lands. A session's join link
  (`GET /v1/occurrences/{id}/join`, a participant inside the join window only) has no provider to come from here, so
  the API runs with `AP_DEMO_JOIN_URL` set to this page and a test tenant's link opens the same fake room, as the
  participant who asked; Join marks their presence through the same webhook.

## Offline

`demo.sh` starts the API and the pages with every HTTP(S) proxy variable pointing at a closed local port and
`NO_PROXY` for loopback: an HTTP client that tried the internet would fail and show it in the logs. During a run:

```sh
tools/demo/offline.sh 120    # two minutes of watching; exit 1 on any connection outside loopback
```

It samples the sockets of the API and the pages, so it can miss a very short connection. The final check is the
rehearsal with Wi-Fi off: the demo must work exactly as with it on, and `offline.sh` must report nothing.

## Phones

A phone installs the web app and runs it offline only over HTTPS (spikes/phone-app/RESULTS.md); plain
`http://<laptop address>` gives it neither. With mkcert and Caddy installed (free; the script installs nothing):

```sh
tools/demo/tls.sh up --listen 192.168.1.20:8443 --name demo-laptop.local   # the laptop's address on the demo network
tools/demo/tls.sh down
```

`--listen` takes one IPv4 address and a port, never every interface. The certificate comes from an authority made for
the demo only (`target/demo/tls/ca`), not this computer's default mkcert one. It prints the steps for each phone:
trust `target/demo/tls/phone-ca.pem` (that authority's public certificate) once, then open the sign-in link at the https address and add the app to the home screen. The proxy reaches the API
over loopback, so `offline.sh` still reports nothing. The phones need a network to the laptop, not the internet: for
the offline rehearsal, use a router with no uplink or the laptop's own hotspot instead of turning Wi-Fi off. Remove the
certificate from each phone after the demo.

## Limits

- The seeded API serves the built-in tutoring pack: a tenant on an external pack directory is not served yet
  (packs/README.md, "Not yet"). Seed specs can use only what that pack declares.
- Dev tokens are made at start-up: a reset invalidates every token from the previous run (the pages re-read
  `target/demo/seeded.json` when they restart, which `reset` does).
- Captured messages live in the API's memory: a reset empties them.
