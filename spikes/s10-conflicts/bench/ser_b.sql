@PICK@
\set n :n + 1
\set ix :run * 10000000 + :client_id * 100000 + :n + 1000000
@CTX@
SELECT series_b(md5('t'||:tno)::uuid, md5('r'||:tno||':'||:ix)::uuid, md5('p'||:tno||':'||:ix)::uuid,
  timestamptz '2029-01-01 10:00', interval '1 hour', :weeks, 'ser');
END;
