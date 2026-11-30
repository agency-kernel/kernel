# Demo laptop bundle (testkit build, demo only)

Built by `.github/workflows/demo-binary.yml` for Apple silicon (`aarch64-apple-darwin`). `BUILD.txt` names the
commit and the tenant of the web app.

**This is a testkit build.** It has dev tokens and the test API (controlled clock, scenarios, channel capture). It is
for the demo laptop only and must never serve real data or be reachable from another machine (it listens on
127.0.0.1 only).

| Path | What |
|---|---|
| `bin/seeded` | the server's `seeded` example: a throw-away database, the seed specs, the API on 127.0.0.1:8090 |
| `app/` | the product web app of one tenant, served under `/app/` when `AP_UI_DIR` names it |
| `tools/demo/` | `demo.sh` (reset, stop, status), `pages.py`, `offline.sh`, `LAPTOP.md` |
| `crates/server/tests/seed/` | the seed specs (`cut.json`, `reports.json` by default) |

## Needs

A local Postgres server with a superuser URL (Homebrew `postgresql@17` or Postgres.app), `psql`, `curl` and
`python3` (Xcode Command Line Tools). No Rust, no Node. See `tools/demo/LAPTOP.md`.

## Run

From the folder this README is in:

```sh
xattr -dr com.apple.quarantine .            # once, if the bundle came through a browser download
export AP_UI_DIR="$PWD/app"                 # serve the web app under http://127.0.0.1:8090/app/
DEMO_DB=postgres://localhost/postgres DEMO_BIN="$PWD/bin/seeded" tools/demo/demo.sh reset
tools/demo/offline.sh 120                   # during a rehearsal with Wi-Fi off: must report nothing
tools/demo/demo.sh stop                     # stop it and drop its database
```

`reset` prints the API, messages and video addresses; every seeded member's token is in `target/demo/seeded.json`.
`tools/demo/README.md` describes the pages and the offline check.

## The demo's own web app

`app/` in this bundle is the web app of a **fixture tenant** (`BUILD.txt` names it): this public workflow builds only
what the public repository holds. The demo's real app comes from the agency's private pack, which the workflow does
not and must not read (no pack, token or secret goes into it). Before the demo:

1. On the machine that has the private pack, build its app as static files:
   `npm run build:app -- --tenants <private pack>/ui/tenants --tenant <agency>` in `spikes/s4-ui`, which writes
   `out/app/<agency>`.
2. Copy that directory to the laptop and replace this bundle's app with it: `rm -rf app && cp -R <copied dir> app`.
3. Restart the server so it serves the new files: `tools/demo/demo.sh reset` (with `AP_UI_DIR` still pointing at
   `app/`). The server reads `AP_UI_DIR` once, at start.

The app is static files only: it holds no secret, and the binary needs no rebuild.
