-- The platform's values move into the database (crates/kernel/src/platform/values.rs, VALUES_SQL).
-- Platform values (ADR 029 item 5): each row is one version of all the values operators set, the newest one holds.
-- Append-only, so the history stays; the reason and the change by key are in the audit log.
CREATE TABLE IF NOT EXISTS platform_values (
  version bigint PRIMARY KEY CHECK (version > 0),
  config jsonb NOT NULL CHECK (jsonb_typeof(config) = 'object'),
  set_at timestamptz NOT NULL DEFAULT now(),
  set_by uuid NOT NULL
);
REVOKE ALL ON platform_values FROM kernel_app;
GRANT SELECT, INSERT ON platform_values TO kernel_app;
