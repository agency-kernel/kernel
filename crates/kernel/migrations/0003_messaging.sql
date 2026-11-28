-- Messaging (docs/messaging.md). The outbox and contact point tables themselves are generated from the catalog
-- (0002_tenant_tables.sql); this migration adds what the generator does not express.

-- Staging is a third environment (ADR 023, GM4): like test it never reaches a live adapter; unlike test it may reach
-- a sandbox adapter, for the tenant's allow-listed test recipients only.
ALTER TABLE tenants DROP CONSTRAINT IF EXISTS tenants_environment_check;
ALTER TABLE tenants ADD CONSTRAINT tenants_environment_check
  CHECK (environment IN ('production', 'staging', 'test'));

-- Closed value lists of the outbox. Own-schema copies get them from 9999_placement_schemas.sql.
ALTER TABLE deliveries DROP CONSTRAINT IF EXISTS deliveries_state_check;
ALTER TABLE deliveries ADD CONSTRAINT deliveries_state_check
  CHECK (state IN ('pending', 'sending', 'unknown', 'checking', 'sent', 'refused', 'dead'));
ALTER TABLE deliveries DROP CONSTRAINT IF EXISTS deliveries_route_check;
ALTER TABLE deliveries ADD CONSTRAINT deliveries_route_check
  CHECK (route IS NULL OR route IN ('adapter', 'capture'));
ALTER TABLE deliveries DROP CONSTRAINT IF EXISTS deliveries_mode_check;
ALTER TABLE deliveries ADD CONSTRAINT deliveries_mode_check
  CHECK (mode IS NULL OR mode IN ('capture', 'sandbox', 'live'));
-- A held row (sending, or checking an unknown result) always has its lease; a sent row its time.
ALTER TABLE deliveries DROP CONSTRAINT IF EXISTS deliveries_lease_check;
ALTER TABLE deliveries ADD CONSTRAINT deliveries_lease_check
  CHECK ((state IN ('sending', 'checking')) = (lease_owner IS NOT NULL AND lease_until IS NOT NULL));
ALTER TABLE deliveries DROP CONSTRAINT IF EXISTS deliveries_sent_check;
ALTER TABLE deliveries ADD CONSTRAINT deliveries_sent_check
  CHECK ((state = 'sent') = (sent_at IS NOT NULL));
