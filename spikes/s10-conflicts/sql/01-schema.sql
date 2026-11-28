-- S10 schema: three designs of the double-booking rule on the S1 data shape (hash partitions by tenant_id, forced RLS).
-- occ_*  : occurrences (S1 columns + room_id + site_id). prov_* : one occupancy row per (occurrence, provider).
--   _c = baseline, no check.  _a = EXCLUDE constraints (added after the load, see 03-indexes.sql).
--   _b = application check (btree lookup index added after the load).
CREATE EXTENSION IF NOT EXISTS btree_gist;

DO $$ DECLARE v text; i int; BEGIN
  FOREACH v IN ARRAY ARRAY['a','b','c'] LOOP
    EXECUTE format($f$CREATE TABLE occ_%1$s (
      tenant_id uuid NOT NULL, id uuid NOT NULL,
      starts_at timestamptz NOT NULL, ends_at timestamptz NOT NULL,
      status text NOT NULL, title text NOT NULL, data jsonb NOT NULL DEFAULT '{}',
      updated_at timestamptz NOT NULL DEFAULT now(),
      room_id uuid, site_id int NOT NULL DEFAULT 0,
      CONSTRAINT occ_%1$s_range CHECK (ends_at > starts_at AND ends_at - starts_at <= interval '12 hours')
    ) PARTITION BY HASH (tenant_id)$f$, v);
    EXECUTE format($f$CREATE TABLE prov_%1$s (
      tenant_id uuid NOT NULL, occurrence_id uuid NOT NULL, party_id uuid NOT NULL,
      starts_at timestamptz NOT NULL, ends_at timestamptz NOT NULL, status text NOT NULL,
      CONSTRAINT prov_%1$s_range CHECK (ends_at > starts_at)
    ) PARTITION BY HASH (tenant_id)$f$, v);
    FOR i IN 0..15 LOOP
      EXECUTE format('CREATE TABLE occ_%s_p%s PARTITION OF occ_%s FOR VALUES WITH (MODULUS 16, REMAINDER %s)', v, i, v, i);
      EXECUTE format('CREATE TABLE prov_%s_p%s PARTITION OF prov_%s FOR VALUES WITH (MODULUS 16, REMAINDER %s)', v, i, v, i);
    END LOOP;
    EXECUTE format('ALTER TABLE occ_%s ADD PRIMARY KEY (tenant_id, id)', v);
    EXECUTE format('ALTER TABLE prov_%s ADD PRIMARY KEY (tenant_id, occurrence_id)', v);
  END LOOP;
END $$;
