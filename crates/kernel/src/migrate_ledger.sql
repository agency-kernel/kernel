-- The migrate role's record of applied migrations (ADR 027, kernel::migrate). Platform data: no tenant column.
-- Written by the owner only; the app role reads it for /readyz.
CREATE TABLE IF NOT EXISTS kernel_migrations (
  name text PRIMARY KEY,
  checksum text NOT NULL,
  applied_at timestamptz NOT NULL DEFAULT now()
);
REVOKE ALL ON kernel_migrations FROM PUBLIC;
GRANT SELECT ON kernel_migrations TO kernel_app;
