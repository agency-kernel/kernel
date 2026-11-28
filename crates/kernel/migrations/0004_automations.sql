-- Durable jobs (docs/automations.md). The table is generated from the catalog (0002_tenant_tables.sql); this
-- migration adds the closed value lists and the lease invariant. Own-schema copies get them from the placement
-- upgrade that runs last (9999_placement_schemas.sql).
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_state_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_state_check
  CHECK (state IN ('pending', 'running', 'done', 'skipped', 'dead'));
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check CHECK (kind IN ('run', 'fanout'));
-- A running job always has its lease, and only a running job has one.
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_lease_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_lease_check
  CHECK ((state = 'running') = (lease_owner IS NOT NULL AND lease_until IS NOT NULL));
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_version_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_version_check CHECK (version >= 1);
