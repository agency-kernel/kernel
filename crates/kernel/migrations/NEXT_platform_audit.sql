-- The audit log (ADR 029 item 4, lane bo-audit-log): the table as the generator writes it
-- (crates/kernel/generated/tenant_tables.sql). One table in public of each database, never in a placement's schema.

-- The audit log (ADR 029): every operator action and every tenant-admin config change, append-only. A row without a
-- tenant is the platform's own. The value of a secret key is never here, only a marker.
CREATE TABLE IF NOT EXISTS audit_log (
  id uuid PRIMARY KEY,
  tenant_id uuid,
  at timestamptz NOT NULL DEFAULT now(),
  by_operator boolean NOT NULL,
  actor_id uuid NOT NULL,
  actor_email text,
  action text NOT NULL CHECK (action <> ''),
  object text NOT NULL CHECK (object <> ''),
  from_value jsonb,
  to_value jsonb,
  reason text NOT NULL CHECK (btrim(reason) <> ''),
  reason_generated boolean NOT NULL,
  CONSTRAINT audit_log_operator CHECK (NOT by_operator OR (actor_email IS NOT NULL AND NOT reason_generated)),
  CONSTRAINT audit_log_tenant CHECK (by_operator OR (tenant_id IS NOT NULL AND actor_email IS NULL))
);
CREATE INDEX IF NOT EXISTS audit_log_newest ON audit_log (tenant_id, at DESC, id DESC);
SELECT kernel_protect('audit_log');
REVOKE ALL ON audit_log FROM kernel_app;
GRANT SELECT, INSERT ON audit_log TO kernel_app;
DROP POLICY IF EXISTS platform_rows ON audit_log;
CREATE POLICY platform_rows ON audit_log USING (tenant_id IS NULL AND current_tenant() IS NULL)
  WITH CHECK (tenant_id IS NULL AND current_tenant() IS NULL);
