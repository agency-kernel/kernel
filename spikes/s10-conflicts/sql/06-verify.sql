-- Correctness checks after a contested run (run as the superuser). verify_hot(label, table suffix, tag).
CREATE OR REPLACE FUNCTION verify_hot(lbl text, v text, tag text)
RETURNS TABLE (attempts bigint, accepted_attempts bigint, refused_attempts bigint, occ_rows bigint, prov_rows bigint,
               room_overlaps bigint, provider_overlaps bigint, false_refusals bigint, distinct_keys bigint)
LANGUAGE plpgsql AS $$
DECLARE hot uuid := md5('t995')::uuid;
BEGIN
  SELECT count(*), count(*) FILTER (WHERE ok), count(*) FILTER (WHERE NOT ok), count(DISTINCT (room, starts_at))
    INTO attempts, accepted_attempts, refused_attempts, distinct_keys FROM att_log WHERE variant = lbl AND test = tag;
  EXECUTE format('SELECT count(*) FROM occ_%s WHERE tenant_id = $1 AND title = $2', v) INTO occ_rows USING hot, 'hot' || tag;
  EXECUTE format($q$SELECT count(*) FROM prov_%1$s p JOIN occ_%1$s o ON o.tenant_id = p.tenant_id AND o.id = p.occurrence_id
                    WHERE p.tenant_id = $1 AND o.title = $2$q$, v) INTO prov_rows USING hot, 'hot' || tag;
  EXECUTE format($q$SELECT count(*) FROM occ_%1$s a JOIN occ_%1$s b ON a.tenant_id = b.tenant_id AND a.room_id = b.room_id AND a.id < b.id
      AND a.status <> 'cancelled' AND b.status <> 'cancelled' AND a.starts_at < b.ends_at AND b.starts_at < a.ends_at
      WHERE a.tenant_id = $1 AND a.title = $2 AND b.title = $2$q$, v) INTO room_overlaps USING hot, 'hot' || tag;
  EXECUTE format($q$SELECT count(*) FROM prov_%1$s a JOIN prov_%1$s b ON a.tenant_id = b.tenant_id AND a.party_id = b.party_id
      AND a.occurrence_id < b.occurrence_id AND a.status <> 'cancelled' AND b.status <> 'cancelled'
      AND a.starts_at < b.ends_at AND b.starts_at < a.ends_at
      WHERE a.tenant_id = $1 AND a.starts_at >= '2030-01-01' AND a.starts_at < '2033-01-01' AND b.starts_at >= '2030-01-01' AND b.starts_at < '2033-01-01'$q$, v)
    INTO provider_overlaps USING hot;
  EXECUTE format($q$SELECT count(*) FROM att_log l WHERE l.variant = $1 AND l.test = $2 AND NOT l.ok
      AND NOT EXISTS (SELECT 1 FROM occ_%1$s o WHERE o.tenant_id = $3 AND o.room_id = l.room AND o.status <> 'cancelled'
                      AND o.starts_at < l.ends_at AND o.ends_at > l.starts_at AND o.title = $4)
      AND NOT EXISTS (SELECT 1 FROM prov_%1$s p WHERE p.tenant_id = $3 AND p.party_id = l.party AND p.status <> 'cancelled'
                      AND p.starts_at < l.ends_at AND p.ends_at > l.starts_at)$q$, v)
    INTO false_refusals USING lbl, tag, hot, 'hot' || tag;
  RETURN NEXT;
END $$;
