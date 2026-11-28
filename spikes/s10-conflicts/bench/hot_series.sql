\set tno 995
\set room random(0, 3)
\set day random(0, 20)
\set ph random(0, 1)
@CTX@
SELECT @FN@(md5('t'||:tno)::uuid, md5('r'||:tno||':'||(340 + :room))::uuid, md5('p'||:tno||':'||(500 + :room))::uuid,
  timestamptz '2031-01-01 10:00' + (:day)::float8 * interval '1 day' + (:ph)::float8 * interval '30 minutes', interval '1 hour', :weeks, 'hotser')::int AS ok \gset
END;
INSERT INTO att_log VALUES ('@V@', 'ser', :tno, md5('r'||:tno||':'||(340 + :room))::uuid, md5('p'||:tno||':'||(500 + :room))::uuid, now(), now(), :ok = 1);
