@PICK@
\set j random(1,20)
\set off random(0,1)
@CTX@
SELECT move_b(md5('t'||:tno)::uuid, md5('bench:'||:tno||':'||:j)::uuid,
  timestamptz '2028-01-01' + (:j)::float8 * interval '6 hours' + (:off)::float8 * interval '90 minutes',
  timestamptz '2028-01-01' + (:j)::float8 * interval '6 hours' + (:off)::float8 * interval '90 minutes' + interval '1 hour');
END;
