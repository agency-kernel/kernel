-- Semantics and refusal reporting on design A (and the conflict report used by both designs). Everything rolls back.
-- Run: psql -f 08-semantics.sql (superuser; switches to the app role, so forced RLS applies).
BEGIN;
SET LOCAL ROLE app;
SELECT set_config('app.tenant_id', md5('t992')::uuid::text, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true) \g /dev/null

-- The conflict report: visible conflicts are listed, hidden ones only counted. "Visible" is decided by the kernel's access
-- residual, here stood in for by an array of site ids. It reads under the caller's tenant only (checked inside).
RESET ROLE;
CREATE FUNCTION conflict_report(t uuid, room uuid, party uuid, s timestamptz, e timestamptz, self uuid, visible_sites int[]) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE r jsonb;
BEGIN
  IF t IS DISTINCT FROM current_tenant() THEN RAISE EXCEPTION 'tenant mismatch' USING ERRCODE = '42501'; END IF;
  WITH c AS (
    SELECT o.id, o.starts_at, o.ends_at, o.site_id, 'room' AS kind FROM occ_a o
      WHERE o.tenant_id = t AND o.room_id = room AND o.status <> 'cancelled' AND o.id IS DISTINCT FROM self
        AND tstzrange(o.starts_at, o.ends_at) && tstzrange(s, e)
    UNION ALL
    SELECT p.occurrence_id, p.starts_at, p.ends_at, o2.site_id, 'provider' FROM prov_a p JOIN occ_a o2 ON o2.tenant_id = p.tenant_id AND o2.id = p.occurrence_id
      WHERE p.tenant_id = t AND p.party_id = party AND p.status <> 'cancelled' AND p.occurrence_id IS DISTINCT FROM self
        AND tstzrange(p.starts_at, p.ends_at) && tstzrange(s, e))
  SELECT jsonb_build_object(
    'visible', coalesce(jsonb_agg(jsonb_build_object('id', id, 'kind', kind, 'starts_at', starts_at, 'ends_at', ends_at))
                         FILTER (WHERE site_id = ANY (visible_sites)), '[]'),
    'hidden_count', count(*) FILTER (WHERE NOT site_id = ANY (visible_sites)))
  INTO r FROM c;
  RETURN r;
END $$;
GRANT EXECUTE ON FUNCTION conflict_report TO app;
SET LOCAL ROLE app;

DO $$
DECLARE t uuid := md5('t992')::uuid; room uuid := md5('semantic-room')::uuid; prov uuid := md5('semantic-prov')::uuid;
        o1 uuid := gen_random_uuid(); o2 uuid := gen_random_uuid(); o3 uuid := gen_random_uuid(); msg text; det text; rep jsonb;
BEGIN
  INSERT INTO occ_a (tenant_id, id, starts_at, ends_at, status, title, room_id, site_id) VALUES
    (t, o1, '2035-01-01 10:00+00', '2035-01-01 11:00+00', 'planned', 'sem', room, 1);
  INSERT INTO prov_a VALUES (t, o1, prov, '2035-01-01 10:00+00', '2035-01-01 11:00+00', 'planned');
  RAISE NOTICE '1 adjacent allowed: %', (SELECT 'inserting [11:00,12:00) next to [10:00,11:00)');
  INSERT INTO occ_a (tenant_id, id, starts_at, ends_at, status, title, room_id, site_id) VALUES
    (t, o2, '2035-01-01 11:00+00', '2035-01-01 12:00+00', 'planned', 'sem', room, 2);
  RAISE NOTICE '1 ok: adjacent slot accepted';
  BEGIN
    INSERT INTO occ_a (tenant_id, id, starts_at, ends_at, status, title, room_id, site_id) VALUES
      (t, gen_random_uuid(), '2035-01-01 10:30+00', '2035-01-01 11:30+00', 'planned', 'sem', room, 3);
    RAISE NOTICE '2 FAIL: overlap accepted';
  EXCEPTION WHEN exclusion_violation THEN
    GET STACKED DIAGNOSTICS msg = MESSAGE_TEXT, det = PG_EXCEPTION_DETAIL;
    RAISE NOTICE '2 overlap refused (23P01). MESSAGE: %', msg;
    RAISE NOTICE '2 DETAIL (never forward to the caller): %', det;
  END;
  -- cancelled rows do not block; a null room never conflicts
  INSERT INTO occ_a (tenant_id, id, starts_at, ends_at, status, title, room_id, site_id) VALUES
    (t, o3, '2035-01-01 10:30+00', '2035-01-01 11:30+00', 'cancelled', 'sem', room, 3);
  RAISE NOTICE '3 ok: cancelled overlapping row accepted';
  BEGIN
    UPDATE occ_a SET status = 'planned' WHERE tenant_id = t AND id = o3;
    RAISE NOTICE '3 FAIL: reactivation accepted';
  EXCEPTION WHEN exclusion_violation THEN RAISE NOTICE '3 ok: re-activating the cancelled row is refused';
  END;
  INSERT INTO occ_a (tenant_id, id, starts_at, ends_at, status, title, room_id, site_id) VALUES
    (t, gen_random_uuid(), '2035-01-01 10:00+00', '2035-01-01 11:00+00', 'planned', 'sem', NULL, 0),
    (t, gen_random_uuid(), '2035-01-01 10:00+00', '2035-01-01 11:00+00', 'planned', 'sem', NULL, 0);
  RAISE NOTICE '4 ok: two rows with no room at the same time accepted';
  UPDATE occ_a SET starts_at = '2035-01-01 10:15+00', ends_at = '2035-01-01 10:45+00' WHERE tenant_id = t AND id = o1;
  RAISE NOTICE '5 ok: a row can move inside its own range (self excluded)';
  BEGIN
    UPDATE occ_a SET starts_at = '2035-01-01 11:30+00', ends_at = '2035-01-01 12:30+00' WHERE tenant_id = t AND id = o1;
    RAISE NOTICE '5 FAIL: move onto another row accepted';
  EXCEPTION WHEN exclusion_violation THEN RAISE NOTICE '5 ok: move onto an occupied slot refused';
  END;
  BEGIN
    INSERT INTO prov_a VALUES (t, o2, prov, '2035-01-01 10:20+00', '2035-01-01 10:40+00', 'planned');
    RAISE NOTICE '6 FAIL: provider double booking accepted';
  EXCEPTION WHEN exclusion_violation THEN RAISE NOTICE '6 ok: provider overlap refused by the occupancy table';
  END;
  -- conflict report: caller sees site 2 only; the conflicting row at site 1 is counted, not shown
  rep := conflict_report(t, room, NULL, '2035-01-01 10:00+00', '2035-01-01 12:00+00', NULL, ARRAY[2]);
  RAISE NOTICE '7 report for a caller who sees site 2 only: %', rep;
  RAISE NOTICE '7 report for a caller who sees both: %', conflict_report(t, room, NULL, '2035-01-01 10:00+00', '2035-01-01 12:00+00', NULL, ARRAY[1, 2]);
  BEGIN
    PERFORM conflict_report(md5('t991')::uuid, room, NULL, '2035-01-01 10:00+00', '2035-01-01 12:00+00', NULL, ARRAY[1]);
  EXCEPTION WHEN insufficient_privilege THEN RAISE NOTICE '7 ok: the report refuses another tenant';
  END;
END $$;

-- Partitioned tables: the constraint must contain the partition key with an equality operator.
RESET ROLE;
CREATE TEMP TABLE pt (tenant_id uuid, room uuid, r tstzrange) PARTITION BY HASH (tenant_id);
CREATE TEMP TABLE pt0 PARTITION OF pt FOR VALUES WITH (MODULUS 2, REMAINDER 0);
CREATE TEMP TABLE pt1 PARTITION OF pt FOR VALUES WITH (MODULUS 2, REMAINDER 1);
DO $$ BEGIN
  BEGIN ALTER TABLE pt ADD EXCLUDE USING gist (room WITH =, r WITH &&); RAISE NOTICE '8 FAIL: accepted without the partition key';
  EXCEPTION WHEN OTHERS THEN RAISE NOTICE '8 without tenant_id: % (%)', SQLERRM, SQLSTATE; END;
  BEGIN ALTER TABLE pt ADD EXCLUDE USING gist (tenant_id WITH =, room WITH =, r WITH &&); RAISE NOTICE '8 ok: accepted with tenant_id WITH =';
  EXCEPTION WHEN OTHERS THEN RAISE NOTICE '8 with tenant_id: % (%)', SQLERRM, SQLSTATE; END;
END $$;
ROLLBACK;
