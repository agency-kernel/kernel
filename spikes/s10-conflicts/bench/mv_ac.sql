@PICK@
\set j random(1,20)
\set off random(0,1)
@CTX@
WITH o AS (UPDATE occ_@V@ SET starts_at = timestamptz '2028-01-01' + (:j)::float8 * interval '6 hours' + (:off)::float8 * interval '90 minutes',
    ends_at = timestamptz '2028-01-01' + (:j)::float8 * interval '6 hours' + (:off)::float8 * interval '90 minutes' + interval '1 hour', updated_at = now()
  WHERE tenant_id = md5('t'||:tno)::uuid AND id = md5('bench:'||:tno||':'||:j)::uuid RETURNING tenant_id, id, starts_at, ends_at)
UPDATE prov_@V@ p SET starts_at = o.starts_at, ends_at = o.ends_at FROM o WHERE p.tenant_id = o.tenant_id AND p.occurrence_id = o.id;
END;
