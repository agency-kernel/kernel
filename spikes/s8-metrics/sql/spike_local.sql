-- Spike-local tenant table: slice 1 has no Party yet (domain model: Party). Same protection as every tenant
-- table (tenant_id first, forced fail-closed RLS, app-role grants). `synthetic` is kernel-owned: set by an
-- audited command in the real kernel (guard GM9), never by a metric or a filter.
CREATE TABLE IF NOT EXISTS parties (
  tenant_id uuid NOT NULL,
  id uuid NOT NULL,
  site_id uuid NOT NULL,
  party_type text NOT NULL CHECK (party_type IN ('learner', 'tutor', 'guardian')),
  status text NOT NULL CHECK (status IN ('active', 'inactive')),
  synthetic boolean NOT NULL DEFAULT false,
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, id)
);
SELECT kernel_protect('parties');
