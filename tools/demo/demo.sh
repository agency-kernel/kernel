#!/usr/bin/env bash
# The demo machine: one command from nothing to a seeded, warm API with its catcher and video pages, all on this
# machine (tools/demo/README.md).
#
#   tools/demo/demo.sh reset [spec.json...]   # fresh database, seed the specs, start the API and the pages, warm up
#   tools/demo/demo.sh stop                   # stop the API and the pages, drop the demo database
#   tools/demo/demo.sh status                 # what runs, where, and on which database
#
# The API is the `seeded` example of the server (crates/server/examples/seeded.rs): a testkit build with dev tokens,
# the test clock and channel capture, so nothing it sends leaves the machine. Without specs it seeds the planning cut
# and the session reports (crates/server/tests/seed/cut.json, reports.json). The tokens and ids of every seeded member
# land in target/demo/seeded.json; the pages read them from there.
#
# Runs on bash 3.2 (macOS): an array that may be empty is expanded as ${a[@]+"${a[@]}"}.
#
# Settings (environment):
#   DEMO_DB       a Postgres superuser URL (creates the throw-away database and the app role). Default: KERNEL_TEST_DB,
#                 else postgres://localhost/postgres (a local Homebrew or Postgres.app server).
#   DEMO_LISTEN   the API's address (127.0.0.1:8090). DEMO_PAGES: the pages' address (127.0.0.1:8091).
#   DEMO_JOIN     the fake join page's address (127.0.0.1:8092): where a session's join action lands.
#   DEMO_BIN      a prebuilt `seeded` binary (a laptop without Rust); otherwise it is built here with cargo.
#   DEMO_PROFILE  the cargo profile to build with (release; `dev` builds faster and runs slower).
#   DEMO_OFFLINE  1: build with `cargo --offline` (every crate already fetched; nothing is downloaded).
#   DEMO_PUMP     seconds between two outbox rounds the pages run, as a worker would (5; 0 = only the button).
#   DEMO_APP_TENANT   the tenant whose web app to build and serve under /app/ (spikes/s4-ui `npm run build:app`);
#                     unset: no app. DEMO_APP_TENANTS: a directory of tenant UI configs (a pack's), passed as
#                     `--tenants`. The server reads its app directory (AP_UI_DIR) once at start-up, so each reset builds
#                     the app first and only then restarts the API. Without DEMO_APP_TENANT, an AP_UI_DIR already set
#                     (a prebuilt app, as in the laptop bundle) is served as it is.
#
# The API and the pages run with HTTP(S)_PROXY pointing at a closed local port (NO_PROXY for loopback): an HTTP
# client that tried to reach the internet would fail loudly in target/demo/api.log instead of succeeding quietly.
# tools/demo/offline.sh watches their connections during a run.
set -euo pipefail
cd "$(dirname "$0")/../.."

STATE=target/demo
DB_URL="${DEMO_DB:-${KERNEL_TEST_DB:-postgres://localhost/postgres}}"
LISTEN="${DEMO_LISTEN:-127.0.0.1:8090}"
PAGES="${DEMO_PAGES:-127.0.0.1:8091}"
JOIN="${DEMO_JOIN:-127.0.0.1:8092}"
PROFILE="${DEMO_PROFILE:-release}"
PUMP="${DEMO_PUMP:-5}"
# A port nothing listens on: the proxy every outbound HTTP request is sent to, and refused by.
BLACKHOLE=http://127.0.0.1:9

log() { echo "[demo] $*" >&2; }
die() { log "$*"; exit 1; }
now() { date +%s; }

need() { command -v "$1" >/dev/null || die "$1 is missing: $2"; }

# Runs psql against the server (the maintenance database of DB_URL), quietly, one value per line.
sql() { psql "$DB_URL" -X -q -t -A -v ON_ERROR_STOP=1 -c "$1"; }

stop_pid() {
  local f=$STATE/$1.pid
  [ -f "$f" ] || return 0
  local pid
  pid=$(cat "$f")
  if kill -0 "$pid" 2>/dev/null; then
    kill "$pid" 2>/dev/null || true
    for _ in $(seq 1 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
    kill -9 "$pid" 2>/dev/null || true
  fi
  rm -f "$f"
}

drop_db() {
  local f=$STATE/db
  [ -f "$f" ] || return 0
  local name
  name=$(cat "$f")
  # Only a database this script recorded, and only one named like the seeded example's (kt_<hex>).
  case "$name" in
    kt_[0-9a-f]*) sql "DROP DATABASE IF EXISTS $name WITH (FORCE)" && log "dropped database $name" ;;
    *) log "not dropping $name: not a seeded database name" ;;
  esac
  rm -f "$f"
}

stop() {
  stop_pid join
  stop_pid pages
  stop_pid api
  drop_db
  rm -f "$STATE/app"
}

binary() {
  if [ -n "${DEMO_BIN:-}" ]; then
    [ -x "$DEMO_BIN" ] || die "DEMO_BIN=$DEMO_BIN is not an executable"
    echo "$DEMO_BIN"
    return
  fi
  need cargo "install Rust (rustup), or set DEMO_BIN to a prebuilt seeded binary"
  local offline=() dir
  [ "${DEMO_OFFLINE:-0}" = 1 ] && offline=(--offline)
  log "building the seeded API (profile $PROFILE)"
  cargo build -q ${offline[@]+"${offline[@]}"} --profile "$PROFILE" -p server --features testkit --example seeded >&2
  case "$PROFILE" in dev) dir=debug ;; *) dir=$PROFILE ;; esac
  echo "${CARGO_TARGET_DIR:-target}/$dir/examples/seeded"
}

# Builds the web app of DEMO_APP_TENANT (from DEMO_APP_TENANTS when set) and prints its directory.
build_app() {
  local ui=spikes/s4-ui tenants=()
  need npm "install Node.js (22) to build the web app, or unset DEMO_APP_TENANT"
  [ -d "$ui/node_modules" ] || die "the web app's dependencies are not installed: (cd $ui && npm ci), once, online"
  if [ -n "${DEMO_APP_TENANTS:-}" ]; then
    [ -d "$DEMO_APP_TENANTS" ] || die "DEMO_APP_TENANTS=$DEMO_APP_TENANTS is not a directory"
    tenants=(--tenants "$(cd "$DEMO_APP_TENANTS" && pwd)")
  fi
  log "building the web app of $DEMO_APP_TENANT"
  mkdir -p "$STATE"
  (cd "$ui" && npm run -s build:app -- ${tenants[@]+"${tenants[@]}"} --tenant "$DEMO_APP_TENANT") >"$STATE/app-build.log" 2>&1 \
    || { tail -n 20 "$STATE/app-build.log" >&2; die "the web app did not build (target/demo/app-build.log)"; }
  local dir="$PWD/$ui/out/app/$DEMO_APP_TENANT"
  [ -f "$dir/index.html" ] || die "the web app build left no $dir/index.html"
  echo "$dir"
}

# The seeded databases on the server, one name per line.
seeded_dbs() { sql "SELECT datname FROM pg_database WHERE datname LIKE 'kt\_%' ORDER BY datname"; }

reset() {
  need psql "install the Postgres client (it comes with Homebrew's postgresql or Postgres.app)"
  need curl "install curl"
  need python3 "install Python 3 (Xcode command line tools on a Mac)"
  local start specs=("$@")
  start=$(now)
  [ ${#specs[@]} -gt 0 ] || specs=(crates/server/tests/seed/cut.json crates/server/tests/seed/reports.json)
  for s in "${specs[@]}"; do [ -f "$s" ] || die "no seed spec at $s"; done
  sql "SELECT 1" >/dev/null || die "cannot reach Postgres at DEMO_DB (a superuser URL)"
  # A built app given as AP_UI_DIR (the laptop bundle, BUNDLE.md) is served as it is; DEMO_APP_TENANT builds one.
  local bin app_dir="${AP_UI_DIR:-}"
  bin=$(binary)
  # The app before the restart: the API takes AP_UI_DIR at start-up and never reads it again.
  [ -z "${DEMO_APP_TENANT:-}" ] || app_dir=$(build_app)
  stop
  mkdir -p "$STATE"
  rm -f "$STATE/seeded.json"
  local before
  before=$(seeded_dbs)
  log "seeding ${specs[*]}"
  # A session's join link (GET /v1/occurrences/{id}/join) opens the fake room of join.py: no video provider here.
  env KERNEL_TEST_DB="$DB_URL" LISTEN="$LISTEN" AP_UI_DIR="$app_dir" AP_DEMO_JOIN_URL="http://$JOIN/join" \
    HTTP_PROXY=$BLACKHOLE HTTPS_PROXY=$BLACKHOLE ALL_PROXY=$BLACKHOLE \
    http_proxy=$BLACKHOLE https_proxy=$BLACKHOLE all_proxy=$BLACKHOLE \
    NO_PROXY=localhost,127.0.0.1,::1 no_proxy=localhost,127.0.0.1,::1 \
    "$bin" "${specs[@]}" "$STATE/seeded.json" >"$STATE/api.log" 2>&1 &
  echo $! >"$STATE/api.pid"
  # Seeding runs before the API listens; the tokens file is written just before.
  for _ in $(seq 1 600); do
    grep -q "listening on" "$STATE/api.log" 2>/dev/null && break
    kill -0 "$(cat "$STATE/api.pid")" 2>/dev/null || { tail -n 30 "$STATE/api.log" >&2; die "the API stopped while seeding"; }
    sleep 0.2
  done
  grep -q "listening on" "$STATE/api.log" || die "the API did not start within 120 s (target/demo/api.log)"
  # The database this run created: the seeded one that was not there before.
  seeded_dbs | grep -vxF -e "${before:-none}" | tail -n 1 >"$STATE/db" || true
  [ -s "$STATE/db" ] || log "warning: could not tell which database this run created; stop will not drop it"
  local seeded=$(( $(now) - start ))
  log "warming up"
  python3 tools/demo/pages.py --warm --api "http://$LISTEN" --seeded "$STATE/seeded.json"
  env HTTP_PROXY=$BLACKHOLE HTTPS_PROXY=$BLACKHOLE http_proxy=$BLACKHOLE https_proxy=$BLACKHOLE \
    NO_PROXY=localhost,127.0.0.1,::1 no_proxy=localhost,127.0.0.1,::1 \
    python3 tools/demo/pages.py --api "http://$LISTEN" --seeded "$STATE/seeded.json" --listen "$PAGES" \
    --pump "$PUMP" >"$STATE/pages.log" 2>&1 &
  echo $! >"$STATE/pages.pid"
  for _ in $(seq 1 50); do curl -fs "http://$PAGES/" >/dev/null 2>&1 && break; sleep 0.1; done
  curl -fs "http://$PAGES/" >/dev/null || die "the pages did not start (target/demo/pages.log)"
  env HTTP_PROXY=$BLACKHOLE HTTPS_PROXY=$BLACKHOLE http_proxy=$BLACKHOLE https_proxy=$BLACKHOLE \
    NO_PROXY=localhost,127.0.0.1,::1 no_proxy=localhost,127.0.0.1,::1 \
    python3 tools/demo/join.py --api "http://$LISTEN" --seeded "$STATE/seeded.json" --listen "$JOIN" >"$STATE/join.log" 2>&1 &
  echo $! >"$STATE/join.pid"
  for _ in $(seq 1 50); do curl -s -o /dev/null "http://$JOIN/join" 2>&1 && break; sleep 0.1; done
  curl -fs "http://$JOIN/join" >/dev/null || die "the join page did not start (target/demo/join.log)"
  if [ -n "$app_dir" ]; then
    curl -fs "http://$LISTEN/app/" >/dev/null || die "the API does not serve the app at /app/ (target/demo/api.log)"
    echo "${DEMO_APP_TENANT:-$app_dir}" >"$STATE/app"
  fi
  log "ready in $(( $(now) - start )) s (seeded in $seeded s)"
  status
}

status() {
  local up=0
  for p in api pages join; do
    if [ -f "$STATE/$p.pid" ] && kill -0 "$(cat "$STATE/$p.pid")" 2>/dev/null; then
      echo "$p: running (pid $(cat "$STATE/$p.pid"))"
      up=$((up + 1))
    else
      echo "$p: stopped"
    fi
  done
  [ -f "$STATE/db" ] && echo "database: $(cat "$STATE/db")"
  if [ "$up" -gt 0 ]; then
    echo "API:      http://$LISTEN   (tokens and ids: $STATE/seeded.json)"
    [ -f "$STATE/app" ] && echo "app:      http://$LISTEN/app/   ($(cat "$STATE/app"))"
    echo "messages: http://$PAGES/messages"
    echo "video:    http://$PAGES/video   (join action: http://$JOIN/join)"
  fi
}

case "${1:-}" in
  reset) shift; reset "$@" ;;
  stop) stop; log "stopped" ;;
  status) status ;;
  *) sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
