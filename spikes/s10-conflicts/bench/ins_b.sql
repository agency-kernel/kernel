@PICK@
\set k random(0,49)
\set n :n + 1
\set ix :run * 10000000 + :client_id * 100000 + :n
\set room :R + 100 + :k
\set party 2 * :R + 100 + :k
@CTX@
SELECT book_b(md5('t'||:tno)::uuid, md5('r'||:tno||':'||:room)::uuid, md5('p'||:tno||':'||:party)::uuid,
  timestamptz '2027-01-01' + (:ix)::float8 * interval '90 minutes', timestamptz '2027-01-01' + (:ix)::float8 * interval '90 minutes' + interval '1 hour', 'ins');
END;
