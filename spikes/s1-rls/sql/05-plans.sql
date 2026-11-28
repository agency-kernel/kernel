SET ROLE app;
SET plan_cache_mode = force_generic_plan;
\echo === tenant 1000 list
BEGIN;
SELECT set_config('app.tenant_id', md5('t1000')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_list(timestamptz) AS SELECT tenant_id, id, starts_at, status, title FROM occurrences WHERE starts_at < $1 ORDER BY starts_at DESC LIMIT 50;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_list('2026-06-01');
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1000 detail
BEGIN;
SELECT set_config('app.tenant_id', md5('t1000')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_detail(uuid) AS SELECT tenant_id, id, status, title, data FROM occurrences WHERE id = $1;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_detail(md5('1000:1234')::uuid);
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1000 detail_parts
BEGIN;
SELECT set_config('app.tenant_id', md5('t1000')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_detail_parts(uuid) AS SELECT tenant_id, id, party_id, role, attendance FROM participations WHERE occurrence_id = $1;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_detail_parts(md5('1000:1234')::uuid);
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1000 party
BEGIN;
SELECT set_config('app.tenant_id', md5('t1000')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_party(uuid) AS SELECT tenant_id, id, occurrence_id, role FROM participations WHERE party_id = $1 ORDER BY occurrence_id LIMIT 50;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_party(md5('p1000:42')::uuid);
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1000 update
BEGIN;
SELECT set_config('app.tenant_id', md5('t1000')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_update(uuid) AS UPDATE occurrences SET status = 'done', updated_at = now() WHERE id = $1;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_update(md5('1000:1234')::uuid);
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1 list
BEGIN;
SELECT set_config('app.tenant_id', md5('t1')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_list(timestamptz) AS SELECT tenant_id, id, starts_at, status, title FROM occurrences WHERE starts_at < $1 ORDER BY starts_at DESC LIMIT 50;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_list('2026-06-01');
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1 detail
BEGIN;
SELECT set_config('app.tenant_id', md5('t1')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_detail(uuid) AS SELECT tenant_id, id, status, title, data FROM occurrences WHERE id = $1;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_detail(md5('1:1234')::uuid);
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1 detail_parts
BEGIN;
SELECT set_config('app.tenant_id', md5('t1')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_detail_parts(uuid) AS SELECT tenant_id, id, party_id, role, attendance FROM participations WHERE occurrence_id = $1;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_detail_parts(md5('1:1234')::uuid);
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1 party
BEGIN;
SELECT set_config('app.tenant_id', md5('t1')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_party(uuid) AS SELECT tenant_id, id, occurrence_id, role FROM participations WHERE party_id = $1 ORDER BY occurrence_id LIMIT 50;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_party(md5('p1:42')::uuid);
ROLLBACK;
DEALLOCATE ALL;
\echo === tenant 1 update
BEGIN;
SELECT set_config('app.tenant_id', md5('t1')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null
PREPARE q_update(uuid) AS UPDATE occurrences SET status = 'done', updated_at = now() WHERE id = $1;
EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, SUMMARY ON) EXECUTE q_update(md5('1:1234')::uuid);
ROLLBACK;
DEALLOCATE ALL;
