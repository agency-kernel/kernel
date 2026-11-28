#!/usr/bin/env bash
# Move the largest tenant from shared tables to its own schema while traffic runs.
# Writes for that tenant are refused (busy) only while the move holds the tenant's lock.
set -euo pipefail
cd "$(dirname "$0")"
NO="${NO:-1000}"; S="t_$NO"
PSQL=(docker exec -i ap-s1-pg psql -X -q -v ON_ERROR_STOP=1 -U postgres -d spike -v no="$NO" -v s="$S")
now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN{printf "%.2f", b-a}'; }

t=$(now)
"${PSQL[@]}" <<'SQL'
SELECT md5('t' || :'no')::uuid AS tid \gset
CREATE SCHEMA :"s";
CREATE TABLE :"s".occurrences (LIKE public.occurrences INCLUDING DEFAULTS);
CREATE TABLE :"s".participations (LIKE public.participations INCLUDING DEFAULTS);
-- copy start marker, with a margin for transactions that started before it
CREATE TABLE IF NOT EXISTS public.cutover_marks (no int PRIMARY KEY, copy_from timestamptz, freeze_at timestamptz, switch_at timestamptz);
ALTER TABLE public.cutover_marks ADD COLUMN IF NOT EXISTS switch_at timestamptz;
-- The app role has transaction_timeout = 5 s, so no transaction older than this margin can still commit.
INSERT INTO public.cutover_marks VALUES (:no, now() - interval '10 seconds', NULL, NULL)
  ON CONFLICT (no) DO UPDATE SET copy_from = excluded.copy_from;
SQL
"${PSQL[@]}" <<'SQL'
SELECT md5('t' || :'no')::uuid AS tid \gset
INSERT INTO :"s".occurrences SELECT * FROM public.occurrences WHERE tenant_id = :'tid';
INSERT INTO :"s".participations SELECT * FROM public.participations WHERE tenant_id = :'tid';
ALTER TABLE :"s".occurrences ADD PRIMARY KEY (tenant_id, id);
CREATE INDEX ON :"s".occurrences (tenant_id, starts_at DESC);
ALTER TABLE :"s".participations ADD PRIMARY KEY (tenant_id, id);
CREATE INDEX ON :"s".participations (tenant_id, occurrence_id);
CREATE INDEX ON :"s".participations (tenant_id, party_id, occurrence_id);
ALTER TABLE :"s".occurrences ENABLE ROW LEVEL SECURITY; ALTER TABLE :"s".occurrences FORCE ROW LEVEL SECURITY;
ALTER TABLE :"s".participations ENABLE ROW LEVEL SECURITY; ALTER TABLE :"s".participations FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON :"s".occurrences USING (tenant_id = current_tenant()) WITH CHECK (tenant_id = current_tenant());
CREATE POLICY tenant_isolation ON :"s".participations USING (tenant_id = current_tenant()) WITH CHECK (tenant_id = current_tenant());
GRANT USAGE ON SCHEMA :"s" TO app;
GRANT SELECT, INSERT, UPDATE, DELETE ON :"s".occurrences, :"s".participations TO app;
ANALYZE :"s".occurrences; ANALYZE :"s".participations;
SQL
echo "bulk copy + indexes (traffic continues): $(since $t) s"

# Catch-up pass without the lock: copy what changed during the bulk copy, so the locked pass is short.
t=$(now)
"${PSQL[@]}" <<'SQL'
SELECT md5('t' || :'no')::uuid AS tid \gset
SELECT copy_from FROM public.cutover_marks WHERE no = :no \gset
UPDATE public.cutover_marks SET copy_from = now() - interval '10 seconds' WHERE no = :no;
INSERT INTO :"s".occurrences SELECT * FROM public.occurrences WHERE tenant_id = :'tid' AND updated_at >= :'copy_from'
  ON CONFLICT (tenant_id, id) DO UPDATE SET status = excluded.status, title = excluded.title, data = excluded.data,
    starts_at = excluded.starts_at, ends_at = excluded.ends_at, updated_at = excluded.updated_at;
INSERT INTO :"s".participations SELECT * FROM public.participations WHERE tenant_id = :'tid' AND updated_at >= :'copy_from'
  ON CONFLICT (tenant_id, id) DO UPDATE SET attendance = excluded.attendance, role = excluded.role, updated_at = excluded.updated_at;
SQL
echo "catch-up copy (traffic continues): $(since $t) s"

t=$(now)
# Write freeze = the time this session holds the tenant's advisory lock EXCLUSIVE. Writers take it SHARED
# without waiting (tenant_ctx), so from the moment this lock is requested new writes are refused (busy) and
# the lock is granted as soon as in-flight writes commit. No sleeps, no dependence on app cache timing.
"${PSQL[@]}" <<'SQL'
SELECT md5('t' || :'no')::uuid AS tid \gset
SELECT pg_advisory_lock(hashtextextended(:'tid', 0));
UPDATE public.cutover_marks SET freeze_at = clock_timestamp() WHERE no = :no;
SELECT copy_from FROM public.cutover_marks WHERE no = :no \gset
INSERT INTO :"s".occurrences SELECT * FROM public.occurrences WHERE tenant_id = :'tid' AND updated_at >= :'copy_from'
  ON CONFLICT (tenant_id, id) DO UPDATE SET status = excluded.status, title = excluded.title, data = excluded.data,
    starts_at = excluded.starts_at, ends_at = excluded.ends_at, updated_at = excluded.updated_at;
INSERT INTO :"s".participations SELECT * FROM public.participations WHERE tenant_id = :'tid' AND updated_at >= :'copy_from'
  ON CONFLICT (tenant_id, id) DO UPDATE SET attendance = excluded.attendance, role = excluded.role, updated_at = excluded.updated_at;
UPDATE public.tenants SET placement = 'own_schema', schema_name = :'s' WHERE no = :no;
UPDATE public.cutover_marks SET switch_at = clock_timestamp() WHERE no = :no;
SELECT pg_advisory_unlock(hashtextextended(:'tid', 0));
SQL
echo "write freeze (lock held: delta copy + switch): $(since $t) s"

"${PSQL[@]}" <<'SQL'
SELECT md5('t' || :'no')::uuid AS tid \gset
SELECT freeze_at, switch_at FROM public.cutover_marks WHERE no = :no \gset
SELECT
  (SELECT count(*) FROM public.occurrences WHERE tenant_id = :'tid') AS shared_occ,
  (SELECT count(*) FROM :"s".occurrences) AS schema_occ,
  (SELECT count(*) FROM public.participations WHERE tenant_id = :'tid') AS shared_part,
  (SELECT count(*) FROM :"s".participations) AS schema_part,
  (SELECT count(*) FROM public.occurrences p WHERE tenant_id = :'tid'
     AND NOT EXISTS (SELECT 1 FROM :"s".occurrences x WHERE x.tenant_id = p.tenant_id AND x.id = p.id
       AND ((x.status = p.status AND x.updated_at = p.updated_at) OR x.updated_at >= :'switch_at'))) AS occ_not_matching,
  (SELECT count(*) FROM :"s".occurrences WHERE updated_at >= :'freeze_at' AND updated_at < :'switch_at') AS writes_during_freeze,
  (SELECT count(*) FROM :"s".occurrences WHERE updated_at >= :'switch_at') AS new_place_writes_after_switch,
  (SELECT count(*) FROM public.occurrences WHERE tenant_id = :'tid' AND updated_at > :'freeze_at') AS shared_writes_after_freeze;
SQL
# Readers that read the old placement before the switch may still be running: wait until every app
# transaction that started before the switch has ended, then delete the shared copy.
until [ "$("${PSQL[@]}" -tAc "SELECT count(*) FROM pg_stat_activity WHERE usename = 'app'
          AND xact_start < (SELECT switch_at FROM public.cutover_marks WHERE no = $NO)")" = 0 ]; do sleep 0.1; done
t=$(now)
"${PSQL[@]}" -c "DELETE FROM public.participations WHERE tenant_id = md5('t$NO')::uuid" -c "DELETE FROM public.occurrences WHERE tenant_id = md5('t$NO')::uuid"
echo "cleanup of shared rows (after switch, not blocking): $(since $t) s"
