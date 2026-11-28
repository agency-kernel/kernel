\set tno 995
\set slot random(0, 199)
\set room random(0, 9)
\set pr random(0, 9)
\set off random(0, 59)
\set rr random(0, 100000)
\if :test = 1
\set off 0
\set rm 320 + :room
\set pt 400 + :room
\elif :test = 2
\set rm 320 + :room
\set pt 400 + :room
\else
\set off 0
\set rm 1000 + :rr
\set pt 400 + :pr
\endif
@CTX@
SELECT @FN@(md5('t'||:tno)::uuid, md5('r'||:tno||':'||:rm)::uuid, md5('p'||:tno||':'||:pt)::uuid,
  timestamptz '2030-01-01' + (:slot)::float8 * interval '60 minutes' + (:off)::float8 * interval '1 minute',
  timestamptz '2030-01-01' + (:slot)::float8 * interval '60 minutes' + (:off)::float8 * interval '1 minute' + interval '1 hour', 'hot@TAG@'@MODE@)::int AS ok \gset
END;
INSERT INTO att_log SELECT '@V@', '@TAG@', :tno, md5('r'||:tno||':'||:rm)::uuid, md5('p'||:tno||':'||:pt)::uuid,
  timestamptz '2030-01-01' + (:slot)::float8 * interval '60 minutes' + (:off)::float8 * interval '1 minute',
  timestamptz '2030-01-01' + (:slot)::float8 * interval '60 minutes' + (:off)::float8 * interval '1 minute' + interval '1 hour', :ok = 1;
