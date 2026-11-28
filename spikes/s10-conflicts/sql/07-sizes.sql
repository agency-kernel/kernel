-- Heap and index sizes (sum over partitions). Run as the superuser.
WITH idx AS (
  SELECT c.relname AS tbl, i.indexrelid::regclass::text AS idx, pg_relation_size(i.indexrelid) AS bytes
  FROM pg_index i JOIN pg_class c ON c.oid = i.indrelid
  WHERE c.relname ~ '^(occ|prov)_[abc]_p[0-9]+$')
SELECT regexp_replace(tbl, '_p[0-9]+$', '') AS tbl, regexp_replace(idx, '_p[0-9]+', '', 'g') AS index,
       pg_size_pretty(sum(bytes)) AS size, sum(bytes) AS bytes
FROM idx GROUP BY 1, 2 ORDER BY 1, 2;
SELECT regexp_replace(relname, '_p[0-9]+$', '') AS tbl, pg_size_pretty(sum(pg_relation_size(oid))) AS heap, sum(reltuples)::bigint AS rows
FROM pg_class WHERE relname ~ '^(occ|prov)_[abc]_p[0-9]+$' AND relkind = 'r' GROUP BY 1 ORDER BY 1;
