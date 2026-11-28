#!/usr/bin/env bash
# Spike S1 driver. Usage: ./run.sh up|seed|plans|ctx|load|load2|pool|top|cutover|hazard|restart|generic|stop|down
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p out
# One spike job per machine: every command except stop/top takes this lock (no waiting: a second job exits).
# The job writes its PID to out/job.pid so `./run.sh stop` stops exactly it and its children (never pkill -f).
LOCK=out/.run.lock
if [ "${1:-}" != stop ] && [ "${1:-}" != top ] && [ -z "${S1_LOCKED:-}" ]; then
  exec 9>"$LOCK"
  flock -n 9 || { echo "[s1] another spike job holds $LOCK (pid $(cat out/job.pid 2>/dev/null)); not started"; exit 75; }
  export S1_LOCKED=1; echo $$ > out/job.pid
fi
PSQL=(docker exec -i ap-s1-pg psql -X -v ON_ERROR_STOP=1 -U postgres -d spike)
now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN{printf "%.1f", b-a}'; }

# Wait while another heavy test job runs on this machine (shared runner).
# Other work on this shared machine runs from ~/lanes (test lanes) or as jest/tsc/eslint/playwright runs.
foreign() { pgrep -fa '/lanes/|jest|stryker|tsc |eslint|playwright test|pip install' | grep -v -e playwright-mcp -e pgrep -c || true; }
wait_idle() {
  while [ "$(foreign)" -gt 0 ] || awk '{exit !($1 > 3)}' /proc/loadavg; do
    echo "[s1] machine busy (foreign=$(foreign), load $(cut -d' ' -f1 /proc/loadavg)), waiting 60 s"; sleep 60
  done
}
# Sample foreign activity during a run so a contaminated run is flagged, not trusted.
watch_foreign() { while sleep 15; do echo "$(date +%T) foreign=$(foreign) load=$(cut -d' ' -f1 /proc/loadavg)"; done > "out/foreign-$1.log" & }

case "${1:-}" in
  up)
    docker compose up -d --build
    until docker exec ap-s1-pg pg_isready -U postgres -d spike >/dev/null 2>&1; do sleep 1; done
    "${PSQL[@]}" -f - < sql/01-schema.sql ;;
  seed)
    wait_idle; t=$(now)
    for b in 0 1 2 3; do
      docker exec -i -e PGOPTIONS='-c synchronous_commit=off' ap-s1-pg \
        psql -X -v ON_ERROR_STOP=1 -U postgres -d spike -v batch=$b -f - < sql/02-seed.sql > out/seed-$b.log 2>&1 &
    done
    wait; echo "seed: $(since $t) s"; t=$(now)
    "${PSQL[@]}" -f - < sql/03-indexes.sql; echo "indexes: $(since $t) s"; t=$(now)
    "${PSQL[@]}" -c 'VACUUM (ANALYZE) occurrences' -c 'VACUUM (ANALYZE) participations'; echo "vacuum: $(since $t) s"
    "${PSQL[@]}" -f - < sql/04-rls.sql
    "${PSQL[@]}" -c "SELECT pg_size_pretty(pg_database_size('spike')) AS db_size,
                     (SELECT count(*) FROM occurrences) AS occurrences, (SELECT count(*) FROM participations) AS participations" ;;
  plans)
    "${PSQL[@]}" -f - < sql/05-plans.sql > out/plans.txt 2>&1
    echo "plans with a Seq Scan: $(grep -c 'Seq Scan' out/plans.txt || true)"; grep -E '^ *(->|Limit|Index|Result|Append|Sort|Execution)' out/plans.txt | head -60 ;;
  load)
    [ "${NO_WAIT:-}" = 1 ] || wait_idle
    (cd client && cargo build --release -q)
    watch_foreign "${OUT:-load}"; wp=$!
    docker exec ap-s1-pg psql -U postgres -d spike -qc 'CREATE EXTENSION IF NOT EXISTS pg_stat_statements; SELECT pg_stat_statements_reset()' >/dev/null
    REQUESTS="${REQUESTS:-10000000}" WORKERS="${WORKERS:-32}" OUT="out/${OUT:-load}.json" client/target/release/s1-client; kill $wp
    echo "foreign samples > 0 during run: $(grep -vc 'foreign=0' "out/foreign-${OUT:-load}.log" || true)" ;;
  top)
    "${PSQL[@]}" -c "SELECT calls, round(mean_plan_time::numeric,3) plan_ms, round(mean_exec_time::numeric,3) exec_ms,
       round((total_plan_time+total_exec_time)::numeric/1000,1) total_s, left(regexp_replace(query,'\\s+',' ','g'),90) q
       FROM pg_stat_statements WHERE userid = 'app'::regrole ORDER BY total_plan_time+total_exec_time DESC LIMIT 12" ;;
  load2)
    [ "${NO_WAIT:-}" = 1 ] || wait_idle
    (cd client2 && cargo build --release -q)
    watch_foreign "${OUT:-load2}"; wp=$!
    docker exec ap-s1-pg psql -U postgres -d spike -qc 'SELECT pg_stat_statements_reset()' >/dev/null
    # Straight to the container addresses: no Docker port proxy in the path (as in production, pooler next to the app).
    BIP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' ap-s1-bouncer)
    PIP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' ap-s1-pg)
    APP_URL="host=$BIP port=6432 user=app password=app dbname=spike" ADMIN_URL="host=$PIP port=5432 user=postgres password=admin dbname=spike" \
      REQUESTS="${REQUESTS:-1000000}" WORKERS="${WORKERS:-32}" OUT="out/${OUT:-load2}.json" client2/target/release/s1-client2; kill $wp
    echo "foreign samples > 0 during run: $(grep -vc 'foreign=0' "out/foreign-${OUT:-load2}.log" || true)" ;;
  pool)
    # Change PgBouncer's server pool size, then restart it: ./run.sh pool 24
    sed -i "s/^default_pool_size = .*/default_pool_size = $2/" pgbouncer/pgbouncer.ini
    docker compose up -d --build bouncer >/dev/null 2>&1; sleep 2; grep default_pool_size pgbouncer/pgbouncer.ini ;;
  ctx)
    "${PSQL[@]}" -f - < sql/06-tenant-ctx.sql
    docker restart -t 1 ap-s1-bouncer >/dev/null ;;  # new server sessions pick up the role's transaction_timeout
  cutover)
    bash cutover.sh ;;
  restart)
    # Robustness: restart the pooler, then kill every app server session, under load. Target: 0 errors.
    REQUESTS="${REQUESTS:-600000}" OUT=restart NO_WAIT=1 ./run.sh load2 > out/restart.log 2>&1 & lp=$!
    sleep 45; echo "== pooler restart $(date +%T)"; docker restart -t 1 ap-s1-bouncer >/dev/null
    sleep 45; echo "== kill app backends $(date +%T)"
    "${PSQL[@]}" -tAc "SELECT count(pg_terminate_backend(pid)) FROM pg_stat_activity WHERE usename = 'app'"
    wait $lp; grep -vE '^\[' out/restart.log | tail -14 ;;
  generic)
    # Generic plans for the app role vs the default (auto), interleaved rounds of ${REQUESTS:-150000}.
    for r in 1 2 3; do
      for m in auto force_generic_plan; do
        "${PSQL[@]}" -qc "ALTER ROLE app SET plan_cache_mode = $m"
        docker restart -t 1 ap-s1-bouncer >/dev/null; sleep 2
        REQUESTS="${REQUESTS:-150000}" OUT="gen-$m-r$r" NO_WAIT=1 ./run.sh load2 > "out/gen-$m-r$r.log" 2>&1
        echo "round $r $m: $(jq -c '{rate_per_s,errors,leaks}' "out/gen-$m-r$r.json")"
      done
    done
    "${PSQL[@]}" -qc "ALTER ROLE app RESET plan_cache_mode" ;;
  stop)
    kill_tree() { local c; for c in $(pgrep -P "$1"); do kill_tree "$c"; done; kill "$1" 2>/dev/null || true; }
    p=$(cat out/job.pid 2>/dev/null || true)
    if [ -n "$p" ] && kill -0 "$p" 2>/dev/null; then kill_tree "$p"; echo "stopped job $p and its children"; else echo "no running job"; fi ;;
  hazard)
    bash hazard.sh ;;
  down)
    docker compose down ;;
  *) echo "usage: $0 up|seed|plans|ctx|load|load2|pool|top|cutover|hazard|restart|generic|stop|down"; exit 2 ;;
esac
