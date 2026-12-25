-- Support access (crates/kernel/src/platform/support.rs, SUPPORT_SQL).
-- Support grants (ADR 029 item 3): an operator's time-boxed, read-only look into one tenant, a row of that tenant. The
-- database holds what no code may loosen: who asked never countersigns, a grant that needs a second operator does not start
-- without one, and it never runs longer than it was asked for.
CREATE TABLE IF NOT EXISTS support_grants (
  id uuid PRIMARY KEY,
  tenant_id uuid NOT NULL,
  reason text NOT NULL CHECK (btrim(reason) <> ''),
  minutes integer NOT NULL CHECK (minutes BETWEEN 1 AND 480),
  needs_second boolean NOT NULL,
  requested_by uuid NOT NULL,
  requested_email text NOT NULL,
  requested_at timestamptz NOT NULL DEFAULT now(),
  lapses_at timestamptz NOT NULL,
  approved_by uuid,
  approved_email text,
  starts_at timestamptz,
  ends_at timestamptz,
  ended_at timestamptz,
  ended_by uuid,
  ended_by_operator boolean,
  CONSTRAINT support_grants_second CHECK (approved_by IS NULL OR approved_by <> requested_by),
  CONSTRAINT support_grants_approved CHECK (starts_at IS NULL OR NOT needs_second OR approved_by IS NOT NULL),
  CONSTRAINT support_grants_window CHECK ((starts_at IS NULL) = (ends_at IS NULL)
    AND (ends_at IS NULL OR ends_at <= starts_at + make_interval(mins => minutes))),
  CONSTRAINT support_grants_ended CHECK ((ended_at IS NULL) = (ended_by IS NULL)
    AND (ended_at IS NULL) = (ended_by_operator IS NULL))
);
CREATE INDEX IF NOT EXISTS support_grants_newest ON support_grants (tenant_id, requested_at DESC, id DESC);
SELECT kernel_protect('support_grants');
REVOKE ALL ON support_grants FROM kernel_app;
GRANT SELECT, INSERT ON support_grants TO kernel_app;
GRANT UPDATE (approved_by, approved_email, starts_at, ends_at, ended_at, ended_by, ended_by_operator)
  ON support_grants TO kernel_app;
