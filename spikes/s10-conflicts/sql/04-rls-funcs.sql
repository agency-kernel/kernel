-- RLS as in S1 on every new table; booking functions for the contested tests; bench rows; attempt log.
DO $$ DECLARE t text; BEGIN
  FOREACH t IN ARRAY ARRAY['occ_a','occ_b','occ_c','prov_a','prov_b','prov_c'] LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('CREATE POLICY tenant_isolation ON %I USING (tenant_id = current_tenant()) WITH CHECK (tenant_id = current_tenant())', t);
    EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO app', t);
  END LOOP;
END $$;

CREATE UNLOGGED TABLE att_log (variant text, test text, tno int, room uuid, party uuid, starts_at timestamptz, ends_at timestamptz, ok boolean);
GRANT INSERT, SELECT ON att_log TO app;

-- (A) constraint: the inserts either succeed or raise 23P01, which the function turns into false.
CREATE FUNCTION book_a(t uuid, room uuid, party uuid, s timestamptz, e timestamptz, tag text) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE oid uuid := gen_random_uuid();
BEGIN
  INSERT INTO occ_a (tenant_id, id, starts_at, ends_at, status, title, room_id) VALUES (t, oid, s, e, 'planned', tag, room);
  INSERT INTO prov_a (tenant_id, occurrence_id, party_id, starts_at, ends_at, status) VALUES (t, oid, party, s, e, 'planned');
  RETURN true;
EXCEPTION WHEN exclusion_violation THEN RETURN false;
END $$;

-- (B) application check. mode 'lock': per (tenant, room) and (tenant, provider) advisory locks, taken in sorted order.
--                         mode 'forupdate': SELECT ... FOR UPDATE on the overlapping rows only (no lock when none exist).
-- The lookup is a btree range scan; the 12 h bound relies on the occ_b_range CHECK (duration <= 12 h).
CREATE FUNCTION book_b(t uuid, room uuid, party uuid, s timestamptz, e timestamptz, tag text, mode text DEFAULT 'lock') RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE oid uuid := gen_random_uuid(); k1 bigint; k2 bigint; hit boolean;
BEGIN
  IF mode = 'lock' THEN
    k1 := hashtextextended(t::text || room::text, 1); k2 := hashtextextended(t::text || party::text, 2);
    PERFORM pg_advisory_xact_lock(least(k1, k2)); PERFORM pg_advisory_xact_lock(greatest(k1, k2));
  END IF;
  IF room IS NOT NULL THEN
    IF mode = 'lock' THEN
      SELECT true INTO hit FROM occ_b WHERE tenant_id = t AND room_id = room AND status <> 'cancelled'
        AND starts_at < e AND ends_at > s AND starts_at > s - interval '12 hours' LIMIT 1;
    ELSE
      SELECT true INTO hit FROM occ_b WHERE tenant_id = t AND room_id = room AND status <> 'cancelled'
        AND starts_at < e AND ends_at > s AND starts_at > s - interval '12 hours' LIMIT 1 FOR UPDATE;
    END IF;
    IF hit THEN RETURN false; END IF;
  END IF;
  IF mode = 'lock' THEN
    SELECT true INTO hit FROM prov_b WHERE tenant_id = t AND party_id = party AND status <> 'cancelled'
      AND starts_at < e AND ends_at > s AND starts_at > s - interval '12 hours' LIMIT 1;
  ELSE
    SELECT true INTO hit FROM prov_b WHERE tenant_id = t AND party_id = party AND status <> 'cancelled'
      AND starts_at < e AND ends_at > s AND starts_at > s - interval '12 hours' LIMIT 1 FOR UPDATE;
  END IF;
  IF hit THEN RETURN false; END IF;
  INSERT INTO occ_b (tenant_id, id, starts_at, ends_at, status, title, room_id) VALUES (t, oid, s, e, 'planned', tag, room);
  INSERT INTO prov_b (tenant_id, occurrence_id, party_id, starts_at, ends_at, status) VALUES (t, oid, party, s, e, 'planned');
  RETURN true;
END $$;

-- (C) no check.
CREATE FUNCTION book_c(t uuid, room uuid, party uuid, s timestamptz, e timestamptz, tag text) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE oid uuid := gen_random_uuid();
BEGIN
  INSERT INTO occ_c (tenant_id, id, starts_at, ends_at, status, title, room_id) VALUES (t, oid, s, e, 'planned', tag, room);
  INSERT INTO prov_c (tenant_id, occurrence_id, party_id, starts_at, ends_at, status) VALUES (t, oid, party, s, e, 'planned');
  RETURN true;
END $$;

-- Series, set-based. A: one statement per table (the constraint checks every row). B: lock, one overlap query for the
-- whole set against the index, one self-overlap check inside the set, then the inserts.
CREATE FUNCTION series_b(t uuid, room uuid, party uuid, first_s timestamptz, dur interval, weeks int, tag text) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE k1 bigint := hashtextextended(t::text || room::text, 1); k2 bigint := hashtextextended(t::text || party::text, 2); hit boolean;
BEGIN
  PERFORM pg_advisory_xact_lock(least(k1, k2)); PERFORM pg_advisory_xact_lock(greatest(k1, k2));
  SELECT true INTO hit FROM (SELECT first_s + w * interval '7 days' AS s, first_s + w * interval '7 days' + dur AS e
                             FROM generate_series(0, weeks - 1) w) n
    WHERE EXISTS (
      SELECT 1 FROM occ_b o WHERE o.tenant_id = t AND o.room_id = room AND o.status <> 'cancelled'
        AND o.starts_at < n.e AND o.ends_at > n.s AND o.starts_at > n.s - interval '12 hours')
    OR EXISTS (
      SELECT 1 FROM prov_b p WHERE p.tenant_id = t AND p.party_id = party AND p.status <> 'cancelled'
        AND p.starts_at < n.e AND p.ends_at > n.s AND p.starts_at > n.s - interval '12 hours') LIMIT 1;
  IF hit THEN RETURN false; END IF;
  -- weekly steps are longer than dur (< 7 days), so rows of one series cannot overlap each other.
  WITH ins AS (
    INSERT INTO occ_b (tenant_id, id, starts_at, ends_at, status, title, room_id)
    SELECT t, gen_random_uuid(), first_s + w * interval '7 days', first_s + w * interval '7 days' + dur, 'planned', tag, room
    FROM generate_series(0, weeks - 1) w RETURNING id, starts_at, ends_at)
  INSERT INTO prov_b SELECT t, id, party, starts_at, ends_at, 'planned' FROM ins;
  RETURN true;
END $$;

CREATE FUNCTION series_a(t uuid, room uuid, party uuid, first_s timestamptz, dur interval, weeks int, tag text) RETURNS boolean
LANGUAGE plpgsql AS $$
BEGIN
  WITH ins AS (
    INSERT INTO occ_a (tenant_id, id, starts_at, ends_at, status, title, room_id)
    SELECT t, gen_random_uuid(), first_s + w * interval '7 days', first_s + w * interval '7 days' + dur, 'planned', tag, room
    FROM generate_series(0, weeks - 1) w RETURNING id, starts_at, ends_at)
  INSERT INTO prov_a SELECT t, id, party, starts_at, ends_at, 'planned' FROM ins;
  RETURN true;
EXCEPTION WHEN exclusion_violation THEN RETURN false;
END $$;
CREATE FUNCTION series_c(t uuid, room uuid, party uuid, first_s timestamptz, dur interval, weeks int, tag text) RETURNS boolean
LANGUAGE plpgsql AS $$
BEGIN
  WITH ins AS (
    INSERT INTO occ_c (tenant_id, id, starts_at, ends_at, status, title, room_id)
    SELECT t, gen_random_uuid(), first_s + w * interval '7 days', first_s + w * interval '7 days' + dur, 'planned', tag, room
    FROM generate_series(0, weeks - 1) w RETURNING id, starts_at, ends_at)
  INSERT INTO prov_c SELECT t, id, party, starts_at, ends_at, 'planned' FROM ins;
  RETURN true;
END $$;

-- Moves. move_a: the constraint refuses; move_b: locks the room and provider of the row, checks everything else
-- (the row itself excluded), then updates; move_c: no check. All keep occupancy in step.
CREATE FUNCTION move_a(t uuid, oid uuid, s timestamptz, e timestamptz) RETURNS boolean
LANGUAGE plpgsql AS $$
BEGIN
  UPDATE occ_a SET starts_at = s, ends_at = e, updated_at = now() WHERE tenant_id = t AND id = oid;
  UPDATE prov_a SET starts_at = s, ends_at = e WHERE tenant_id = t AND occurrence_id = oid;
  RETURN true;
EXCEPTION WHEN exclusion_violation THEN RETURN false;
END $$;
CREATE FUNCTION move_c(t uuid, oid uuid, s timestamptz, e timestamptz) RETURNS boolean
LANGUAGE plpgsql AS $$
BEGIN
  UPDATE occ_c SET starts_at = s, ends_at = e, updated_at = now() WHERE tenant_id = t AND id = oid;
  UPDATE prov_c SET starts_at = s, ends_at = e WHERE tenant_id = t AND occurrence_id = oid;
  RETURN true;
END $$;
CREATE FUNCTION move_b(t uuid, oid uuid, s timestamptz, e timestamptz) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE room uuid; party uuid; k1 bigint; k2 bigint; hit boolean;
BEGIN
  SELECT room_id INTO room FROM occ_b WHERE tenant_id = t AND id = oid;
  SELECT party_id INTO party FROM prov_b WHERE tenant_id = t AND occurrence_id = oid;
  k1 := hashtextextended(t::text || room::text, 1); k2 := hashtextextended(t::text || party::text, 2);
  PERFORM pg_advisory_xact_lock(least(k1, k2)); PERFORM pg_advisory_xact_lock(greatest(k1, k2));
  SELECT true INTO hit FROM occ_b WHERE tenant_id = t AND room_id = room AND id <> oid AND status <> 'cancelled'
    AND starts_at < e AND ends_at > s AND starts_at > s - interval '12 hours' LIMIT 1;
  IF hit THEN RETURN false; END IF;
  SELECT true INTO hit FROM prov_b WHERE tenant_id = t AND party_id = party AND occurrence_id <> oid AND status <> 'cancelled'
    AND starts_at < e AND ends_at > s AND starts_at > s - interval '12 hours' LIMIT 1;
  IF hit THEN RETURN false; END IF;
  UPDATE occ_b SET starts_at = s, ends_at = e, updated_at = now() WHERE tenant_id = t AND id = oid;
  UPDATE prov_b SET starts_at = s, ends_at = e WHERE tenant_id = t AND occurrence_id = oid;
  RETURN true;
END $$;
GRANT EXECUTE ON FUNCTION book_a, book_b, book_c, series_a, series_b, series_c, move_a, move_b, move_c TO app;
