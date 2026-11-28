@PICK@
\set n :n + 1
\set ix :run * 10000000 + :client_id * 100000 + :n + 1000000
@CTX@
WITH o AS (INSERT INTO occ_@V@ (tenant_id, id, starts_at, ends_at, status, title, room_id)
  SELECT md5('t'||:tno)::uuid, gen_random_uuid(), timestamptz '2029-01-01 10:00' + w * interval '7 days',
         timestamptz '2029-01-01 11:00' + w * interval '7 days', 'planned', 'ser', md5('r'||:tno||':'||:ix)::uuid
  FROM generate_series(0, :weeks - 1) w RETURNING tenant_id, id, starts_at, ends_at, status)
INSERT INTO prov_@V@ SELECT tenant_id, id, md5('p'||:tno||':'||:ix)::uuid, starts_at, ends_at, status FROM o;
END;
