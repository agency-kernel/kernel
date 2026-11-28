#!/usr/bin/env bash
# Spike S10 driver (runs on the shared runner, under ~/ap-slot). Usage: ap-slot ./run.sh up|setup|bench <label>|all|down
# Data: a copy of the S1 data volume (never the volume itself); labels: a = EXCLUDE, b = advisory lock, bf = FOR UPDATE only,
# c = no check, s = S1's own occurrences table (read paths only).
set -euo pipefail
cd "$(dirname "$0")"; HERE=$PWD
mkdir -p out gen
C=ap-conflict-pg
PSQL=(docker exec -i $C psql -X -q -v ON_ERROR_STOP=1 -U postgres -d spike)
now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN{printf "%.1f", b-a}'; }
RUN=${RUN:-0}

up() {
  docker volume inspect ap-conflict-pgdata >/dev/null   # created by copying the S1 volume read-only (see README)
  docker rm -f $C >/dev/null 2>&1 || true
  docker run -d --name $C --cpus 8 --memory 14g --shm-size 8g -e POSTGRES_PASSWORD=admin \
    -v ap-conflict-pgdata:/var/lib/postgresql/data -v "$HERE":/w postgres:17 postgres \
    -c shared_buffers=6GB -c effective_cache_size=16GB -c work_mem=32MB -c maintenance_work_mem=2GB -c max_wal_size=16GB \
    -c checkpoint_timeout=15min -c max_connections=200 -c max_parallel_maintenance_workers=4 -c random_page_cost=1.1 \
    -c jit=off -c track_io_timing=on -c deadlock_timeout=1s >/dev/null
  until docker exec $C pg_isready -U postgres -d spike >/dev/null 2>&1; do sleep 1; done
  docker exec $C pgbench --version; "${PSQL[@]}" -tAc "select version()"
}

setup() {
  : > out/build.txt
  "${PSQL[@]}" -c "DROP TABLE IF EXISTS scope; CREATE TABLE scope AS SELECT no FROM tenants WHERE no <= 100 OR no BETWEEN 801 AND 820 OR no IN (992, 995)"
  t=$(now); "${PSQL[@]}" -f - < sql/01-schema.sql; echo "schema: $(since $t) s" | tee -a out/build.txt
  t=$(now)
  for b in 0 1 2 3; do
    docker exec -i -e PGOPTIONS='-c synchronous_commit=off' $C psql -X -v ON_ERROR_STOP=1 -U postgres -d spike -v batch=$b -f - < sql/02-gen.sql > out/gen-$b.log 2>&1 &
  done; wait; echo "generate occ_c + prov_c (scoped): $(since $t) s" | tee -a out/build.txt
  t=$(now)
  for b in 0 1 2 3; do
    docker exec -i -e PGOPTIONS='-c synchronous_commit=off' $C psql -X -v ON_ERROR_STOP=1 -U postgres -d spike -v batch=$b -f - < sql/02b-copy.sql > out/copy-$b.log 2>&1 &
  done; wait; echo "copy into a and b: $(since $t) s" | tee -a out/build.txt
  for v in c b a; do
    echo "== indexes $v" | tee -a out/build.txt
    "${PSQL[@]}" -v v=$v -f - < sql/03-indexes.sql 2>&1 | tee -a out/build.txt
  done
  t=$(now); "${PSQL[@]}" -c "VACUUM (ANALYZE) occ_a" -c "VACUUM (ANALYZE) occ_b" -c "VACUUM (ANALYZE) occ_c" \
     -c "VACUUM (ANALYZE) prov_a" -c "VACUUM (ANALYZE) prov_b" -c "VACUUM (ANALYZE) prov_c"; echo "vacuum analyze: $(since $t) s" | tee -a out/build.txt
  "${PSQL[@]}" -f - < sql/04-rls-funcs.sql; "${PSQL[@]}" -f - < sql/05-bench-rows.sql; "${PSQL[@]}" -f - < sql/06-verify.sql
  "${PSQL[@]}" -f - < sql/07-sizes.sql | tee out/sizes.txt
}

expand() { # label table book series mode
  docker exec $C python3 -c 1 2>/dev/null && true
  python3 bench/expand.py "gen/$1" "$@"
}

pb() { # name clients limit labels -f... ; extra -D after
  local name=$1 c=$2 lim=$3 labels=$4; shift 4
  RUN=$((RUN + 1))
  docker exec $C bash -c "rm -f /tmp/pb/$name.*; mkdir -p /tmp/pb; cd /tmp/pb && pgbench -n -M prepared -U app -d spike -c $c -j $((c > 8 ? 8 : c)) $lim \
    --log-prefix /tmp/pb/$name -l --failures-detailed -D run=$RUN -D n=0 $*" > out/$name.txt 2>&1 || true
  docker exec $C bash -c "cat /tmp/pb/$name.* 2>/dev/null; rm -f /tmp/pb/$name.*" > out/$name.log
  python3 bench/summ.py out "$name" "$labels" | tee -a out/summary.tsv
  rm -f out/$name.log
}

clean_all() { # table suffix
  "${PSQL[@]}" -c "DELETE FROM prov_$1 p USING occ_$1 o WHERE o.tenant_id = p.tenant_id AND o.id = p.occurrence_id AND o.title IN ('ins','ser')" \
    -c "DELETE FROM occ_$1 WHERE title IN ('ins','ser')" -c "VACUUM occ_$1" -c "VACUUM prov_$1"
}
hot_verify() { # label table tag name
  "${PSQL[@]}" -At -F $'\t' -c "SELECT '$4', * FROM verify_hot('$1', '$2', '$3')" | tee -a out/verify.tsv
  "${PSQL[@]}" -c "DELETE FROM prov_$2 p USING occ_$2 o WHERE o.tenant_id = p.tenant_id AND o.id = p.occurrence_id AND o.tenant_id = md5('t995')::uuid AND o.title LIKE 'hot%'" \
    -c "DELETE FROM occ_$2 WHERE tenant_id = md5('t995')::uuid AND title LIKE 'hot%'" -c "TRUNCATE att_log"
}

bench() { # label
  local L=$1 V BOOK SER MODE="" INS MV SERS
  case $L in
    a) V=a BOOK=book_a SER=series_a INS=ins_ac MV=mv_ac SERS=ser_ac;;
    b) V=b BOOK=book_b SER=series_b INS=ins_b MV=mv_b SERS=ser_b;;
    bf) V=b BOOK=book_b SER=series_b MODE=forupdate;;
    c) V=c BOOK=book_c SER=series_c INS=ins_ac MV=mv_ac SERS=ser_ac;;
    s) V=c BOOK=book_c SER=series_c;;
  esac
  python3 bench/expand.py "gen/$L" "$L" "$V" "$BOOK" "$SER" $MODE
  local G=/w/gen/$L
  if [ "$L" = s ]; then
    pb "$L-read16" 16 "-T 10" list,detail -f $G/list.sql@60 -f $G/detail.sql@40
    return
  fi
  if [ "$L" != bf ] && [ -z "${HOT_ONLY:-}" ]; then
    pb "$L-read16" 16 "-T 10" list,detail -f $G/list.sql@60 -f $G/detail.sql@40
    [ -n "${QUICK:-}" ] || pb "$L-ins-c1" 1 "-T 10" ins -f $G/$INS.sql
    pb "$L-ins-c16" 16 "-T 10" ins -f $G/$INS.sql
    [ -n "${QUICK:-}" ] || pb "$L-ins-c32" 32 "-T 10" ins -f $G/$INS.sql
    [ -n "${QUICK:-}" ] || pb "$L-mv-c1" 1 "-T 8" mv -f $G/$MV.sql
    pb "$L-mv-c16" 16 "-T 10" mv -f $G/$MV.sql
    [ -n "${QUICK:-}" ] || pb "$L-mv-c32" 32 "-T 10" mv -f $G/$MV.sql
    pb "$L-ser52" 1 "-t 100" ser52 -f $G/$SERS.sql -D weeks=52
    pb "$L-ser500" 1 "-t 15" ser500 -f $G/$SERS.sql -D weeks=500
    [ -n "${QUICK:-}" ] || pb "$L-mix16" 16 "-T 15" list,detail,ins,mv -f $G/list.sql@35 -f $G/detail.sql@25 -f $G/$INS.sql@15 -f $G/$MV.sql@15
    [ -n "${QUICK:-}" ] || pb "$L-mix32" 32 "-T 15" list,detail,ins,mv -f $G/list.sql@35 -f $G/detail.sql@25 -f $G/$INS.sql@15 -f $G/$MV.sql@15
    clean_all "$V"
  fi
  for c in ${HOT_C:-16 32}; do
    for tag in exact:1 part:2 prov:3; do
      if [ "$L" = bf ] && [ "${tag%%:*}" = prov ]; then continue; fi
      pb "$L-hot-${tag%%:*}-c$c" $c "-T ${HOT_T:-10}" ${tag%%:*} -f $G/hot_${tag%%:*}.sql -D test=${tag##*:}
      hot_verify "$L" "$V" "${tag%%:*}" "$L-hot-${tag%%:*}-c$c"
    done
    if [ "$L" = bf ]; then continue; fi
    pb "$L-hotser-c$c" $c "-T ${HOT_T:-10}" hotser -f $G/hot_series.sql -D weeks=52
    "${PSQL[@]}" -At -F $'\t' -c "SELECT '$L-hotser-c$c', count(*), count(*) FILTER (WHERE ok), count(*) FILTER (WHERE NOT ok) FROM att_log WHERE variant='$L' AND test='ser'" | tee -a out/verify.tsv
    "${PSQL[@]}" -At -F $'\t' -c "SELECT '$L-hotser-c$c', * FROM verify_hot('$L', '$V', 'ser')" | tee -a out/verify.tsv
    "${PSQL[@]}" -c "DELETE FROM prov_$V p USING occ_$V o WHERE o.tenant_id = p.tenant_id AND o.id = p.occurrence_id AND o.tenant_id = md5('t995')::uuid AND o.title LIKE 'hot%'" \
      -c "DELETE FROM occ_$V WHERE tenant_id = md5('t995')::uuid AND title LIKE 'hot%'" -c "TRUNCATE att_log"
  done
}

case "${1:-}" in
  up) up;;
  setup) setup;;
  bench) bench "$2";;
  quick) HOT_ONLY=1 QUICK=1 HOT_C=16 bench a; for l in b bf c; do QUICK=1 HOT_C=16 bench $l; done; "${PSQL[@]}" -f - < sql/07-sizes.sql | tee out/sizes-after.txt;;
  all) up; setup; for l in c a b bf s; do bench $l; done;;
  down) docker rm -f $C;;
  *) echo "usage: $0 up|setup|bench <a|b|bf|c|s>|all|down"; exit 2;;
esac
