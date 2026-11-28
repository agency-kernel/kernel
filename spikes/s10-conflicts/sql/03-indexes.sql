-- Run with -v v=a|b|c. Each statement is timed (\timing); the driver keeps the output.
\timing on
SET maintenance_work_mem = '2GB'; SET max_parallel_maintenance_workers = 4;
SELECT format('CREATE INDEX occ_%s_tenant_starts ON occ_%s (tenant_id, starts_at DESC)', :'v', :'v') \gexec
SELECT :'v' = 'a' AS is_a, :'v' = 'b' AS is_b \gset
\if :is_a
  \echo -- EXCLUDE on occurrences (room)
  ALTER TABLE occ_a ADD CONSTRAINT occ_a_room_excl EXCLUDE USING gist
    (tenant_id WITH =, room_id WITH =, tstzrange(starts_at, ends_at) WITH &&) WHERE (status <> 'cancelled');
  \echo -- EXCLUDE on provider occupancy
  ALTER TABLE prov_a ADD CONSTRAINT prov_a_party_excl EXCLUDE USING gist
    (tenant_id WITH =, party_id WITH =, tstzrange(starts_at, ends_at) WITH &&) WHERE (status <> 'cancelled');
\endif
\if :is_b
  \echo -- btree lookup index on occurrences (room)
  CREATE INDEX occ_b_room ON occ_b (tenant_id, room_id, starts_at) WHERE room_id IS NOT NULL AND status <> 'cancelled';
  \echo -- btree lookup index on provider occupancy
  CREATE INDEX prov_b_party ON prov_b (tenant_id, party_id, starts_at) WHERE status <> 'cancelled';
\endif
