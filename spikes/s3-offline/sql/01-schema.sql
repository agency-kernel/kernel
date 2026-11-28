-- Spike S3 schema: the S1 shape (shared tables, tenant_id first in every key, hash partitions, forced fail-closed
-- RLS), small, plus what offline sync needs: a site and a provider on each row, and the materialized access scope.
CREATE ROLE app LOGIN PASSWORD 'app' NOSUPERUSER NOBYPASSRLS;
-- A write that waits on a lock fails fast (the API answers 5xx and the device retries) instead of hanging.
ALTER ROLE app SET lock_timeout = '2s';
-- PowerSync reads the snapshot and the WAL with BYPASSRLS: the generated sync config is the only read boundary.
CREATE ROLE powersync_role LOGIN PASSWORD 'powersync' REPLICATION BYPASSRLS;

CREATE TABLE tenants (
  id uuid PRIMARY KEY,
  no int UNIQUE NOT NULL,
  name text NOT NULL
);

CREATE TABLE sites (
  tenant_id uuid NOT NULL REFERENCES tenants,
  id uuid NOT NULL,
  name text NOT NULL,
  PRIMARY KEY (tenant_id, id)
);

CREATE TABLE occurrences (
  tenant_id uuid NOT NULL,
  id uuid NOT NULL,
  site_id uuid NOT NULL,
  provider_id uuid,
  starts_at timestamptz NOT NULL,
  ends_at timestamptz NOT NULL,
  status text NOT NULL CHECK (status IN ('planned', 'done', 'cancelled', 'archived')),
  title text NOT NULL,
  notes text,
  data jsonb NOT NULL DEFAULT '{}',          -- server-only column: never selected by the sync config
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, id)
) PARTITION BY HASH (tenant_id);

CREATE TABLE participations (
  tenant_id uuid NOT NULL,
  id uuid NOT NULL,
  occurrence_id uuid NOT NULL,
  site_id uuid NOT NULL,                    -- denormalized from the occurrence so the stream can scope it
  party_id uuid NOT NULL,
  role text NOT NULL,
  attendance text NOT NULL DEFAULT 'pending' CHECK (attendance IN ('pending', 'present', 'absent', 'excused')),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, id)
) PARTITION BY HASH (tenant_id);

CREATE TABLE parties (
  tenant_id uuid NOT NULL,
  id uuid NOT NULL,
  site_id uuid NOT NULL,
  name text NOT NULL,
  phone text,
  email text,
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, id)
);

DO $$ BEGIN
  FOR i IN 0..3 LOOP
    EXECUTE format('CREATE TABLE occurrences_p%s PARTITION OF occurrences FOR VALUES WITH (MODULUS 4, REMAINDER %s)', i, i);
    EXECUTE format('CREATE TABLE participations_p%s PARTITION OF participations FOR VALUES WITH (MODULUS 4, REMAINDER %s)', i, i);
  END LOOP;
END $$;

-- Access inputs (what Cedar evaluates): roles with an optional site scope. Server only, never synced.
CREATE TABLE user_roles (
  tenant_id uuid NOT NULL,
  user_id uuid NOT NULL,
  role text NOT NULL CHECK (role IN ('coordinator', 'tutor')),
  scope_site uuid,
  PRIMARY KEY (tenant_id, user_id, role, scope_site)
);
ALTER TABLE user_roles ALTER COLUMN scope_site SET DEFAULT '00000000-0000-0000-0000-000000000000';

-- Materialized Cedar scope = the device read grant. The kernel compiles it from the same policies as the API
-- (coordinator-scope -> kind 'site', tutor-own -> kind 'party'); here a trigger stands in for the kernel.
-- Replicated to PowerSync as a parameter table only.
CREATE TABLE sync_scopes (
  tenant_id uuid NOT NULL,
  user_id uuid NOT NULL,
  kind text NOT NULL CHECK (kind IN ('site', 'party')),
  ref uuid NOT NULL,
  PRIMARY KEY (tenant_id, user_id, kind, ref)
);

CREATE FUNCTION refresh_sync_scopes(t uuid, u uuid) RETURNS void LANGUAGE sql AS $$
  WITH wanted AS (
    SELECT 'site'::text AS kind, scope_site AS ref FROM user_roles
     WHERE tenant_id = t AND user_id = u AND role = 'coordinator'
       AND scope_site <> '00000000-0000-0000-0000-000000000000'
    UNION
    SELECT 'party', u FROM user_roles WHERE tenant_id = t AND user_id = u AND role = 'tutor'
  ), gone AS (
    DELETE FROM sync_scopes s WHERE s.tenant_id = t AND s.user_id = u
       AND NOT EXISTS (SELECT 1 FROM wanted w WHERE w.kind = s.kind AND w.ref = s.ref)
  )
  INSERT INTO sync_scopes (tenant_id, user_id, kind, ref)
  SELECT t, u, kind, ref FROM wanted ON CONFLICT DO NOTHING;
$$;

CREATE FUNCTION user_roles_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF TG_OP IN ('UPDATE', 'DELETE') THEN PERFORM refresh_sync_scopes(OLD.tenant_id, OLD.user_id); END IF;
  IF TG_OP IN ('INSERT', 'UPDATE') THEN PERFORM refresh_sync_scopes(NEW.tenant_id, NEW.user_id); END IF;
  RETURN NULL;
END $$;
CREATE TRIGGER user_roles_scope AFTER INSERT OR UPDATE OR DELETE ON user_roles
  FOR EACH ROW EXECUTE FUNCTION user_roles_changed();

-- API write path bookkeeping (server only).
-- Idempotency: one key per (tenant, user, key), bound to the op by a hash of (op, table, id, data). Only final
-- outcomes are stored (applied, kept_server, or a rejection the API decided); transient errors are never stored.
CREATE TABLE api_idempotency (
  tenant_id uuid NOT NULL,
  user_id uuid NOT NULL,
  key text NOT NULL,
  op_hash text NOT NULL,
  result jsonb,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, user_id, key)
);
CREATE TABLE api_write_log (
  tenant_id uuid NOT NULL,
  seq bigserial,
  user_id uuid NOT NULL,
  key text NOT NULL,
  tbl text NOT NULL,
  row_id uuid NOT NULL,
  outcome text NOT NULL,
  at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_id, seq)
);
