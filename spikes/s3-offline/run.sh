#!/usr/bin/env bash
# Spike S3 driver. Usage: ./run.sh gen|up|seed|test|unit|down|all|logs|app-check
#   gen        dev keys (first time), sync config + publication + client schemas, then the config check
#   up         Postgres 17 (schema + RLS), publication, PowerSync service; waits until healthy
#   seed       small seed (3 tenants), replicated through the WAL
#   test       stack tests (isolation, forged parameters, revocation, 50 offline writes, conflicts, slot)
#   unit       config-check tests only (no stack)
#   down       stop everything and delete volumes and .local
#   all        gen, up, seed, unit, test, down
#   app-check  npm install + tsc --noEmit in app/ (no native build)
#   api        stub API on 127.0.0.1:56080 with dev tokens on (for the Expo app)
set -euo pipefail
cd "$(dirname "$0")"
PSQL=(docker exec -i ap-s3-pg psql -X -q -v ON_ERROR_STOP=1 -U postgres -d spike)

deps() { [ -d node_modules ] || npm ci --no-audit --no-fund --loglevel=error; }

wait_healthy() {
  local name=$1 i
  for i in $(seq 1 90); do
    [ "$(docker inspect -f '{{.State.Health.Status}}' "$name" 2>/dev/null)" = healthy ] && return 0
    sleep 2
  done
  echo "[s3] $name not healthy"; docker logs --tail 40 "$name"; return 1
}

case "${1:-}" in
  gen)
    deps
    [ -f .local/keys/private.pem ] || echo "[s3] generating dev keys in .local/keys (never committed)"
    node tools/jwt-issuer.ts init
    node tools/gen-sync-config.ts
    node tools/check-sync-config.ts ;;
  up)
    [ -f .local/powersync/service.yaml ] || { echo "[s3] run ./run.sh gen first"; exit 1; }
    docker compose up -d pg
    wait_healthy ap-s3-pg
    "${PSQL[@]}" < .local/powersync/publication.sql
    docker compose up -d powersync
    wait_healthy ap-s3-powersync
    echo "[s3] up: Postgres 127.0.0.1:57432, PowerSync http://127.0.0.1:58080" ;;
  seed)
    "${PSQL[@]}" < sql/03-seed.sql
    "${PSQL[@]}" -c "SELECT (SELECT count(*) FROM occurrences) occ, (SELECT count(*) FROM participations) part,
                            (SELECT count(*) FROM parties) parties, (SELECT count(*) FROM sync_scopes) scopes" ;;
  unit)
    deps
    node --test --test-reporter=spec test/check.test.ts test/api-unit.test.ts 2>&1 | tail -n 12 ;;
  test)
    deps
    node --test --test-concurrency=1 --test-reporter=spec \
      test/isolation.test.ts test/forged.test.ts test/revocation.test.ts \
      test/offline-writes.test.ts test/conflicts.test.ts test/write-authz.test.ts test/idempotency.test.ts \
      test/slot.test.ts 2>&1 | tee .local/test.log | tail -n 60 ;;
  logs)
    docker logs --tail "${2:-60}" ap-s3-powersync ;;
  down)
    docker compose down -v --remove-orphans
    rm -rf .local ;;
  all)
    "$0" gen && "$0" up && "$0" seed && "$0" unit && "$0" test; rc=$?
    "$0" down; exit $rc ;;
  api)
    deps
    S3_DEV_TOKENS=1 exec node api/stub-api.ts ;;
  app-check)
    (cd app && npm install --no-audit --no-fund --loglevel=error && npx tsc --noEmit && echo "[s3] app tsc OK") ;;
  *)
    sed -n '2,12p' "$0"; exit 2 ;;
esac
