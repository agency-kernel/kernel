#!/usr/bin/env bash
# Test services for a cloud session (or any Linux box with Docker): Postgres 17 for the kernel tests and, on request,
# the S4 UI dependencies. Idempotent and non-interactive: a second run reuses what is already there.
#
#   eval "$(tools/cloud-test/setup.sh)"          # Postgres; prints the KERNEL_TEST_DB exports on stdout
#   eval "$(tools/cloud-test/setup.sh pg ui)"    # also `npm ci` in spikes/s4-ui
#   tools/cloud-test/setup.sh compose=spikes/s3-offline   # pre-pull a compose project's registry images
#   tools/cloud-test/setup.sh image              # only pull the Postgres image (sandbox.sh restore does this)
#   tools/cloud-test/setup.sh down               # remove the container
#   eval "$(tools/cloud-test/setup.sh reset)"    # recreate Postgres empty (and PgBouncer if it ran): frees its tmpfs
#                                                # when test databases filled it (tools/lanes/disk.sh says so)
#
# Logs go to stderr, so stdout is only the export lines.
# Overrides: CLOUD_PG_PORT (55433), CLOUD_PG_NAME (ap-cloud-pg), CLOUD_PG_DURABLE=1 (keep fsync and a disk data dir).
set -euo pipefail
cd "$(dirname "$0")/../.."

PORT="${CLOUD_PG_PORT:-55433}"
NAME="${CLOUD_PG_NAME:-ap-cloud-pg}"
# Docker Hub rate-limits anonymous pulls from shared egress IPs (429), so pull_hub falls back to mirrors.
IMAGE=postgres:17
PASSWORD=postgres # throwaway local container, bound to 127.0.0.1 only
# PgBouncer in transaction mode in front of it, for the pooled-connection test (ADR 027). Same image and digest as CI.
PGB_PORT="${CLOUD_PGB_PORT:-56432}"
PGB_NAME="${CLOUD_PGB_NAME:-ap-cloud-pgb}"
PGB_IMAGE=edoburu/pgbouncer@sha256:8638aa563607256d3c7440437534195f1066a92b68015d89ae9d6b935b444a6d

log() { echo "[cloud-test] $*" >&2; }
now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN{printf "%.1f", b-a}'; }

ensure_docker() {
  docker info >/dev/null 2>&1 && return 0
  command -v dockerd >/dev/null || { log "no docker daemon and no dockerd binary"; exit 1; }
  [ "$(id -u)" = 0 ] || { log "docker daemon not running and not root: start it yourself"; exit 1; }
  log "starting dockerd"
  local logf="${TMPDIR:-/tmp}/cloud-test-dockerd.log"
  nohup dockerd >"$logf" 2>&1 &
  for _ in $(seq 1 60); do docker info >/dev/null 2>&1 && return 0; sleep 0.5; done
  log "dockerd did not start; last lines of $logf:"; tail -n 20 "$logf" >&2; exit 1
}

# scripts/mutate.sh copies the repo with rsync; the cloud image lacks it.
ensure_rsync() {
  command -v rsync >/dev/null && return 0
  [ "$(id -u)" = 0 ] || { log "rsync missing and not root: install it for scripts/mutate.sh"; return 0; }
  log "installing rsync (needed by scripts/mutate.sh)"
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq rsync >/dev/null 2>&1 \
    || { apt-get update -qq >/dev/null 2>&1 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq rsync >/dev/null 2>&1; } \
    || log "could not install rsync; mutation runs will fail"
}

# Docker Hub reference -> local image of the same name, trying the mirrors in turn. Other registries are pulled as is.
pull_hub() {
  local ref=$1 first="" path src
  docker image inspect "$ref" >/dev/null 2>&1 && return 0
  case "$ref" in */*) first=${ref%%/*} ;; esac # a registry host is the first of several segments
  case "$first" in
    *.*|*:*|localhost) log "pulling $ref"; docker pull -q "$ref" >/dev/null; return ;;
  esac
  case "$ref" in */*) path=$ref ;; *) path=library/$ref ;; esac
  for src in "docker.io/$path" "mirror.gcr.io/$path" "public.ecr.aws/docker/$path"; do
    log "pulling $src"
    if docker pull -q "$src" >/dev/null 2>&1; then
      [ "$src" = "docker.io/$path" ] || docker tag "$src" "$ref"
      return 0
    fi
  done
  log "could not pull $ref (tried docker.io, mirror.gcr.io, public.ecr.aws)"; return 1
}

# Pre-pull the registry images of a compose project so `docker compose up` finds them locally. Images the project
# builds itself are skipped; a failed pull is reported and the next image tried.
ensure_compose_images() {
  local dir=$1 built img rc=0
  built=$(cd "$dir" && docker compose config --format json | node -e '
    const c = JSON.parse(require("fs").readFileSync(0, "utf8"));
    for (const [n, s] of Object.entries(c.services)) if (s.build) console.log(s.image ?? `${c.name}-${n}`);')
  for img in $(cd "$dir" && docker compose config --images); do
    grep -qxF "$img" <<<"$built" && continue
    pull_hub "$img" || rc=1
  done
  return $rc
}

ensure_pg() {
  local state
  # A failed inspect still prints an empty line, so test its exit status rather than its output.
  if ! state=$(docker container inspect -f '{{.State.Status}}' "$NAME" 2>/dev/null); then state=missing; fi
  case "$state" in
    running) log "$NAME already running" ;;
    missing)
      # Fast throwaway settings: every test creates and drops its own database, nothing here must survive a crash.
      local fast=(--tmpfs /var/lib/postgresql/data)
      local opts=(-c fsync=off -c synchronous_commit=off -c full_page_writes=off -c max_connections=300)
      if [ -n "${CLOUD_PG_DURABLE:-}" ]; then fast=(); opts=(-c max_connections=300); fi
      # --shm-size: Docker's default /dev/shm is 64 MB, and a full `check.sh test` run fills it late with 32 MB
      # dynamic shared memory segments (E53100 "could not resize shared memory segment", then a backend crash in a
      # migration). It is a cap, not a reservation: Postgres uses a few MB of it.
      docker run -d --name "$NAME" --shm-size=1g ${fast[@]+"${fast[@]}"} -e POSTGRES_PASSWORD="$PASSWORD" \
        -p "127.0.0.1:$PORT:5432" "$IMAGE" postgres "${opts[@]}" >/dev/null ;;
    *) docker start "$NAME" >/dev/null ;;
  esac
  # -h 127.0.0.1: the image's init phase runs a socket-only server; TCP answers only once the real one is up.
  for _ in $(seq 1 120); do
    docker exec "$NAME" pg_isready -q -U postgres -h 127.0.0.1 2>/dev/null && break
    sleep 0.25
  done
  docker exec "$NAME" psql -X -q -U postgres -h 127.0.0.1 -tAc 'SELECT 1' >/dev/null \
    || { log "$NAME is not answering"; docker logs --tail 20 "$NAME" >&2; exit 1; }
  log "$(docker exec "$NAME" psql -X -U postgres -h 127.0.0.1 -tAc 'SHOW server_version') on 127.0.0.1:$PORT"
}

# One server connection per database (DEFAULT_POOL_SIZE=1), so the test's two tenants share it. Protocol-level
# prepared statements on (the kernel prepares its statements). The app role's password is the test harness's.
ensure_pgbouncer() {
  local state
  if ! state=$(docker container inspect -f '{{.State.Status}}' "$PGB_NAME" 2>/dev/null); then state=missing; fi
  case "$state" in
    running) log "$PGB_NAME already running" ;;
    missing)
      docker pull -q "$PGB_IMAGE" >/dev/null
      docker run -d --name "$PGB_NAME" --network host \
        -e DB_HOST=127.0.0.1 -e DB_PORT="$PORT" -e DB_USER=kernel_app -e DB_PASSWORD=kernel_app \
        -e AUTH_TYPE=scram-sha-256 -e POOL_MODE=transaction -e DEFAULT_POOL_SIZE=1 -e MAX_PREPARED_STATEMENTS=200 \
        -e LISTEN_ADDR=127.0.0.1 -e LISTEN_PORT="$PGB_PORT" "$PGB_IMAGE" >/dev/null ;;
    *) docker start "$PGB_NAME" >/dev/null ;;
  esac
  for _ in $(seq 1 40); do
    (exec 3<>"/dev/tcp/127.0.0.1/$PGB_PORT") 2>/dev/null && { log "pgbouncer on 127.0.0.1:$PGB_PORT"; return 0; }
    sleep 0.25
  done
  log "$PGB_NAME is not listening"; docker logs --tail 20 "$PGB_NAME" >&2; exit 1
}

ensure_ui() {
  if [ -d spikes/s4-ui/node_modules ]; then log "spikes/s4-ui/node_modules present"; else
    log "npm ci in spikes/s4-ui"
    (cd spikes/s4-ui && npm ci --no-audit --no-fund --loglevel=error >&2)
  fi
  # The pinned Playwright may want a headless-shell revision the machine does not have, and its CDN may be blocked.
  # Then use the newest pre-installed headless shell. Not the full chrome binary: it requests /favicon.ico, and the
  # e2e tests fail on that console 404.
  local dir="${PLAYWRIGHT_BROWSERS_PATH:-$HOME/.cache/ms-playwright}" want have
  want=$(node -e 'const b=require("./spikes/s4-ui/node_modules/playwright-core/browsers.json").browsers;
    console.log(b.find(x=>x.name==="chromium-headless-shell").revision)')
  if [ -d "$dir/chromium_headless_shell-$want" ]; then return 0; fi
  have=$(find "$dir" -maxdepth 3 -type f -name chrome-headless-shell -path '*chromium_headless_shell-*' 2>/dev/null \
    | sort -V | tail -n 1)
  if [ -n "$have" ]; then
    log "Playwright wants headless shell $want; using $have"
    UI_ENV="export PW_CHROMIUM_PATH=$have"
  else
    log "no headless shell $want under $dir: run 'npx playwright install chromium' where its CDN is reachable"
  fi
}

[ $# -gt 0 ] || set -- pg
if [ "$1" = down ]; then docker rm -f "$NAME" "$PGB_NAME" >/dev/null 2>&1 || true; log "removed $NAME $PGB_NAME"; exit 0; fi
if [ "$1" = reset ]; then
  # Every test database goes with the container; a full tmpfs cannot even answer DROP DATABASE, so recreate it.
  shift
  ensure_docker
  had_pgb=$(docker container inspect -f '{{.State.Status}}' "$PGB_NAME" 2>/dev/null || true)
  docker rm -f "$NAME" "$PGB_NAME" >/dev/null 2>&1 || true
  log "reset: removed $NAME $PGB_NAME"
  if [ "$had_pgb" = running ]; then set -- pg pgbouncer "$@"; else set -- pg "$@"; fi
fi

UI_ENV=""
t=$(now)
for part in "$@"; do
  case "$part" in
    pg) ensure_docker; ensure_rsync; pull_hub "$IMAGE"; ensure_pg ;;
    image) ensure_docker; pull_hub "$IMAGE" ;;
    compose=*) ensure_docker; ensure_compose_images "${part#compose=}" ;;
    pgbouncer) ensure_docker; ensure_pgbouncer ;;
    ui) ensure_ui ;;
    *) log "unknown part: $part (pg, image, pgbouncer, ui, compose=<dir>, down, reset)"; exit 2 ;;
  esac
done
log "ready in $(since "$t") s"
case " $* " in
  *" pg "*)
    echo "export KERNEL_TEST_DB=postgres://postgres:$PASSWORD@127.0.0.1:$PORT/postgres"
    echo "export KERNEL_REQUIRE_DB=1" ;;
esac
case " $* " in
  *" pgbouncer "*)
    echo "export KERNEL_TEST_PGBOUNCER=127.0.0.1:$PGB_PORT"
    echo "export KERNEL_REQUIRE_PGBOUNCER=1" ;;
esac
[ -z "$UI_ENV" ] || echo "$UI_ENV"
