-- Platform operators (ADR 029, lane bo-operator-identity): the table as the generator writes it
-- (crates/kernel/generated/tenant_tables.sql). Platform data: no tenant_id, listed in crates/fitness/allow.yaml
-- `platform_tables`. No tenant table changes, so placements are untouched.

-- Platform operators (ADR 029): the people who run the platform, one row per subject of the operator identity
-- project. Platform data, never a tenant's: an operator is no member of any tenant and has no account link. The app
-- role only reads it: the first operator is added by the database owner (docs/deploy.md).
CREATE TABLE IF NOT EXISTS platform_operators (
  id uuid PRIMARY KEY,
  issuer text NOT NULL CHECK (issuer <> ''),
  subject text NOT NULL CHECK (subject <> ''),
  email text NOT NULL CHECK (email <> ''),
  role text NOT NULL CONSTRAINT platform_operators_role CHECK (role IN ('platform_admin', 'support', 'read_only')),
  removed_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (issuer, subject)
);
REVOKE ALL ON platform_operators FROM kernel_app;
GRANT SELECT ON platform_operators TO kernel_app;
