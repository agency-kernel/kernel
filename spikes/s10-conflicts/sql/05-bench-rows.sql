-- 20 movable rows per tenant per variant (rooms R+1..R+20, own provider each, 6 h apart from 2028-01-01).
DO $$ DECLARE v text; BEGIN
  FOREACH v IN ARRAY ARRAY['a','b','c'] LOOP
    EXECUTE format($f$
      WITH x AS (SELECT t.id, t.no, CASE t.size_class WHEN 'small' THEN 4 WHEN 'medium' THEN 16 ELSE 120 END r, j
                 FROM tenants t, generate_series(1, 20) j WHERE t.no IN (SELECT no FROM scope)),
      o AS (INSERT INTO occ_%1$s (tenant_id, id, starts_at, ends_at, status, title, room_id)
            SELECT id, md5('bench:' || no || ':' || j)::uuid, timestamptz '2028-01-01' + j * interval '6 hours',
                   timestamptz '2028-01-01' + j * interval '6 hours' + interval '1 hour', 'planned', 'bench',
                   md5('r' || no || ':' || (r + j))::uuid FROM x RETURNING tenant_id, id, starts_at, ends_at)
      INSERT INTO prov_%1$s SELECT o.tenant_id, o.id, md5('p' || x.no || ':' || (2 * x.r + x.j))::uuid, o.starts_at, o.ends_at, 'planned'
      FROM o JOIN x ON x.id = o.tenant_id AND o.id = md5('bench:' || x.no || ':' || x.j)::uuid$f$, v);
  END LOOP;
END $$;
