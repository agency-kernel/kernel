-- Spike S1 schema. Shared tables, hash-partitioned by tenant, forced RLS.
CREATE ROLE app LOGIN PASSWORD 'app' NOSUPERUSER NOBYPASSRLS;

CREATE TABLE tenants (
  id uuid PRIMARY KEY,
  no int UNIQUE NOT NULL,
  size_class text NOT NULL,
  occ_count int NOT NULL,
  parties int NOT NULL,
  placement text NOT NULL DEFAULT 'shared',   -- shared | moving | own_schema
  schema_name text
);

CREATE TABLE occurrences (
  tenant_id uuid NOT NULL,
  id uuid NOT NULL,
  starts_at timestamptz NOT NULL,
  ends_at timestamptz NOT NULL,
  status text NOT NULL,
  title text NOT NULL,
  data jsonb NOT NULL DEFAULT '{}',
  updated_at timestamptz NOT NULL DEFAULT now()
) PARTITION BY HASH (tenant_id);

CREATE TABLE participations (
  tenant_id uuid NOT NULL,
  id uuid NOT NULL,
  occurrence_id uuid NOT NULL,
  party_id uuid NOT NULL,
  role text NOT NULL,
  attendance text NOT NULL,
  updated_at timestamptz NOT NULL DEFAULT now()
) PARTITION BY HASH (tenant_id);

DO $$ BEGIN
  FOR i IN 0..15 LOOP
    EXECUTE format('CREATE TABLE occurrences_p%s PARTITION OF occurrences FOR VALUES WITH (MODULUS 16, REMAINDER %s)', i, i);
    EXECUTE format('CREATE TABLE participations_p%s PARTITION OF participations FOR VALUES WITH (MODULUS 16, REMAINDER %s)', i, i);
  END LOOP;
END $$;

INSERT INTO tenants (no, id, size_class, occ_count, parties)
SELECT no, md5('t' || no)::uuid, cls, occ, greatest(50, occ / 20)
FROM (
  SELECT no,
         CASE WHEN no <= 800 THEN 'small' WHEN no <= 990 THEN 'medium' ELSE 'large' END AS cls,
         CASE WHEN no <= 800 THEN 2000 WHEN no <= 990 THEN 40000 ELSE 1080000 END AS occ
  FROM generate_series(1, 1000) no
) s;
