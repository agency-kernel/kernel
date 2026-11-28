@PICK@
\set k random(0,49)
\set n :n + 1
\set ix :run * 10000000 + :client_id * 100000 + :n
\set room :R + 100 + :k
\set party 2 * :R + 100 + :k
@CTX@
WITH o AS (INSERT INTO occ_@V@ (tenant_id, id, starts_at, ends_at, status, title, room_id)
  VALUES (md5('t'||:tno)::uuid, gen_random_uuid(), timestamptz '2027-01-01' + (:ix)::float8 * interval '90 minutes',
          timestamptz '2027-01-01' + (:ix)::float8 * interval '90 minutes' + interval '1 hour', 'planned', 'ins', md5('r'||:tno||':'||:room)::uuid)
  RETURNING tenant_id, id, starts_at, ends_at, status)
INSERT INTO prov_@V@ SELECT tenant_id, id, md5('p'||:tno||':'||:party)::uuid, starts_at, ends_at, status FROM o;
END;
