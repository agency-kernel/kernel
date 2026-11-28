#!/usr/bin/env bash
# Spike S9 driver. Usage: ./run.sh up | setup | test [filter] | mutate | down | all
#
# No container images could be pulled on the spike machine, so this runs Zitadel's v4.20.6 release binary
# (checksum-verified) against a local Postgres cluster from apt, and our three Node services directly.
# Heavy steps take the shared machine lock (AP_HEAVY_LOCK, default ~/ap-heavy.lock), like S7.
set -euo pipefail
cd "$(dirname "$0")"
# State (Zitadel PATs, secrets, results) lives in .local; S9_LOCAL points a scratch copy (scripts/mutate.sh) at it.
LOCAL="${S9_LOCAL:-$PWD/.local}"
LOCK="${AP_HEAVY_LOCK:-$HOME/ap-heavy.lock}"
ZVER=v4.20.6
ZSHA=fe5a8a54f8dd64862b9f087c368dc10952d516c9d276d778aed47e58bbc8ecad
PGBIN="${PGBIN:-$(ls -d /usr/lib/postgresql/*/bin | sort -V | tail -1)}"
PGPORT=18432
# -o: the command does not inherit the lock descriptor, so a daemon started by a heavy step (Zitadel) cannot hold it.
heavy() { flock -o "$LOCK" "$@"; }
now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN{printf "%.1f", b-a}'; }
asPg() { su postgres -s /bin/sh -c "$*"; }

secrets() {
  mkdir -p "$LOCAL"/{bin,bootstrap,state,results,logs,outbox}
  [ -f "$LOCAL/.env" ] && return
  umask 077
  {
    echo "PG_PASSWORD=$(openssl rand -hex 16)"
    echo "ZITADEL_MASTERKEY=$(openssl rand -hex 16)"   # exactly 32 characters
    echo "ZITADEL_ADMIN_PASSWORD=Aa1!$(openssl rand -hex 12)"
    echo "ADMIN_TOKEN=$(openssl rand -hex 24)"         # test-only admin routes of our services
    echo "LOGIN_COOKIE_KEY=$(openssl rand -hex 32)"    # HMAC key for CSRF tokens and flow cookies
  } > "$LOCAL/.env"
}
envload() { set -a; . "$LOCAL/.env"; set +a; }

zitadel_bin() {
  [ -x "$LOCAL/bin/zitadel" ] && return
  local d; d=$(mktemp -d)
  curl -sSfL -o "$d/z.tgz" "https://github.com/zitadel/zitadel/releases/download/$ZVER/zitadel-linux-amd64.tar.gz"
  echo "$ZSHA  $d/z.tgz" | sha256sum -c -
  tar -xzf "$d/z.tgz" -C "$d" && cp "$d/zitadel-linux-amd64/zitadel" "$LOCAL/bin/zitadel" && rm -rf "$d"
}

pg_up() {
  if [ ! -d "$LOCAL/pg" ]; then
    install -d -o postgres -g postgres "$LOCAL/pg"
    printf '%s' "$PG_PASSWORD" > "$LOCAL/pg.pw"; chown postgres "$LOCAL/pg.pw"
    asPg "$PGBIN/initdb -D '$LOCAL/pg' -U postgres --pwfile='$LOCAL/pg.pw' -A scram-sha-256 >/dev/null"
    rm -f "$LOCAL/pg.pw"
  fi
  asPg "$PGBIN/pg_ctl -D '$LOCAL/pg' status" >/dev/null 2>&1 || asPg "$PGBIN/pg_ctl -D '$LOCAL/pg' -l '$LOCAL/pg/server.log' -w -o \"-p $PGPORT -k /tmp -c listen_addresses=127.0.0.1 -c shared_buffers=128MB -c max_connections=60\" start" >/dev/null
  PGPASSWORD="$PG_PASSWORD" psql -h 127.0.0.1 -p $PGPORT -U postgres -tAc "SELECT 1 FROM pg_database WHERE datname='zitadel'" | grep -q 1 \
    || PGPASSWORD="$PG_PASSWORD" psql -h 127.0.0.1 -p $PGPORT -U postgres -c 'CREATE DATABASE zitadel' >/dev/null
}

# Zitadel's outbound calls are SSRF-filtered (private ranges denied by default). Keep the default list and carve
# out only the mock agency SSO's address 127.0.0.77 (the complement of 127.0.0.77/32 inside 127.0.0.0/8).
DENY="localhost,0.0.0.0/8,10.0.0.0/8,100.64.0.0/10,127.0.0.0/26,127.0.0.64/29,127.0.0.72/30,127.0.0.76/32,127.0.0.78/31,127.0.0.80/28,127.0.0.96/27,127.0.0.128/25,127.0.1.0/24,127.0.2.0/23,127.0.4.0/22,127.0.8.0/21,127.0.16.0/20,127.0.32.0/19,127.0.64.0/18,127.0.128.0/17,127.1.0.0/16,127.2.0.0/15,127.4.0.0/14,127.8.0.0/13,127.16.0.0/12,127.32.0.0/11,127.64.0.0/10,127.128.0.0/9,169.254.0.0/16,172.16.0.0/12,192.168.0.0/16,198.18.0.0/15,::/128,::1/128,fc00::/7,fe80::/10"

zitadel_up() {
  local first=0; [ -f "$LOCAL/bootstrap/admin.pat" ] || first=1
  (
    export ZITADEL_PORT=18080 ZITADEL_EXTERNALDOMAIN=localhost ZITADEL_EXTERNALPORT=18080 ZITADEL_EXTERNALSECURE=false \
      ZITADEL_TLS_ENABLED=false \
      ZITADEL_DATABASE_POSTGRES_DSN="postgresql://postgres:$PG_PASSWORD@127.0.0.1:$PGPORT/zitadel?sslmode=disable" \
      ZITADEL_FIRSTINSTANCE_ORG_NAME=platform \
      ZITADEL_FIRSTINSTANCE_ORG_HUMAN_USERNAME=root-admin \
      ZITADEL_FIRSTINSTANCE_ORG_HUMAN_PASSWORD="$ZITADEL_ADMIN_PASSWORD" \
      ZITADEL_FIRSTINSTANCE_ORG_HUMAN_PASSWORDCHANGEREQUIRED=false \
      ZITADEL_FIRSTINSTANCE_ORG_MACHINE_MACHINE_USERNAME=s9-setup \
      ZITADEL_FIRSTINSTANCE_ORG_MACHINE_MACHINE_NAME="S9 setup" \
      ZITADEL_FIRSTINSTANCE_ORG_MACHINE_PAT_EXPIRATIONDATE=2027-12-31T00:00:00Z \
      ZITADEL_FIRSTINSTANCE_PATPATH="$LOCAL/bootstrap/admin.pat" \
      ZITADEL_FIRSTINSTANCE_ORG_LOGINCLIENT_MACHINE_USERNAME=s9-login-client \
      ZITADEL_FIRSTINSTANCE_ORG_LOGINCLIENT_MACHINE_NAME="S9 login client" \
      ZITADEL_FIRSTINSTANCE_ORG_LOGINCLIENT_PAT_EXPIRATIONDATE=2027-12-31T00:00:00Z \
      ZITADEL_FIRSTINSTANCE_LOGINCLIENTPATPATH="$LOCAL/bootstrap/login-client.pat" \
      ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_REQUIRED=false \
      ZITADEL_LOGSTORE_ACCESS_STDOUT_ENABLED=false \
      ZITADEL_HTTPCLIENT_DENYLIST="$DENY" \
      ZITADEL_MACHINE_IDENTIFICATION_PRIVATEIP_ENABLED=false \
      ZITADEL_MACHINE_IDENTIFICATION_HOSTNAME_ENABLED=true \
      ZITADEL_MACHINE_IDENTIFICATION_WEBHOOK_ENABLED=false
    # Machine id for Zitadel's id generator: from the hostname. The default (private IP, then a cloud metadata
    # call) panics on a host without a private address.
    cmd=start; [ $first = 1 ] && cmd=start-from-init
    nohup "$LOCAL/bin/zitadel" $cmd --masterkeyFromEnv --tlsMode disabled > "$LOCAL/logs/zitadel.log" 2>&1 &
    echo $! > "$LOCAL/zitadel.pid"
  )
  for i in $(seq 1 120); do
    curl -sf -o /dev/null http://localhost:18080/debug/ready && return
    sleep 0.5
  done
  echo "zitadel not ready"; tail -30 "$LOCAL/logs/zitadel.log"; exit 1
}

svc() { # name file port
  local name=$1 file=$2
  [ -f "$LOCAL/$name.pid" ] && kill "$(cat "$LOCAL/$name.pid")" 2>/dev/null || true
  nohup node "$file" > "$LOCAL/logs/$name.log" 2>&1 &
  echo $! > "$LOCAL/$name.pid"
}
services() {
  envload
  export S9_LOCAL="$LOCAL" ZITADEL_ISSUER=http://localhost:18080 STATE_FILE="$LOCAL/state/state.json"
  svc sso src/sso/server.ts
  svc login src/login/server.ts
  svc rp src/rp/server.ts
  for u in http://127.0.0.77:18081/healthz http://127.0.0.1:18100/healthz http://127.0.0.1:18090/healthz; do
    for i in $(seq 1 40); do curl -sf -o /dev/null "$u" && break; sleep 0.25; done
    curl -sf -o /dev/null "$u" || { echo "not up: $u"; tail -20 "$LOCAL"/logs/*.log; exit 1; }
  done
}
stop() { for p in rp login sso zitadel; do [ -f "$LOCAL/$p.pid" ] && kill "$(cat "$LOCAL/$p.pid")" 2>/dev/null || true; rm -f "$LOCAL/$p.pid"; done
  [ -d "$LOCAL/pg" ] && asPg "$PGBIN/pg_ctl -D '$LOCAL/pg' -m fast stop" >/dev/null 2>&1 || true; }

case "${1:-}" in
  up)
    secrets; envload; zitadel_bin
    t=$(now); heavy bash -c "$(declare -f asPg pg_up zitadel_up); PGBIN='$PGBIN' PGPORT=$PGPORT LOCAL='$LOCAL' DENY='$DENY' PG_PASSWORD='$PG_PASSWORD' ZITADEL_ADMIN_PASSWORD='$ZITADEL_ADMIN_PASSWORD' ZITADEL_MASTERKEY='$ZITADEL_MASTERKEY'; export ZITADEL_MASTERKEY; pg_up; zitadel_up"
    echo "up (Postgres + Zitadel ready): $(since "$t") s" | tee "$LOCAL/results/up.txt"
    # Check (lesson S35): no daemon started by a heavy step may keep the shared lock.
    flock -n "$LOCK" true || { echo "shared lock still held after up (a daemon inherited it)"; exit 1; } ;;
  setup)
    envload; export S9_LOCAL="$LOCAL"
    t=$(now); node tests/setup.ts | tee "$LOCAL/results/setup.json"; echo "setup: $(since "$t") s"
    services ;;
  services) services ;;
  test)
    "$0" setup
    envload; export S9_LOCAL="$LOCAL"
    heavy node --test --test-concurrency=1 --test-timeout=600000 --test-reporter=spec ${2:+--test-name-pattern="$2"} tests/*.test.ts | tee "$LOCAL/results/test.txt" ;;
  check)
    # One mutation check from the repository runner (tests/mutations.d/spike-s9-login.yaml): restart the login and the app from
    # this copy's sources against the running Zitadel, then run the named tests (TAP, for `fails_with`).
    shift; pattern="$1"; shift
    services >/dev/null
    envload; export S9_LOCAL="$LOCAL" ZITADEL_ISSUER=http://localhost:18080 STATE_FILE="$LOCAL/state/state.json"
    node --test --test-concurrency=1 --test-timeout=600000 --test-reporter=tap --test-name-pattern="$pattern" "$@" ;;
  mutate) "$0" setup; envload; export S9_LOCAL="$LOCAL"; heavy node tests/mutate.ts ${2:-} | tee "$LOCAL/results/mutation.txt" ;;
  down) stop; rm -rf "$LOCAL/pg" "$LOCAL/bootstrap" "$LOCAL/state" ;;
  stop) stop ;;
  all) "$0" up && "$0" test ;;
  *) echo "usage: $0 up|setup|services|test [pattern]|check <pattern> <test files>|mutate [ids|from:id]|stop|down|all"; exit 2 ;;
esac
