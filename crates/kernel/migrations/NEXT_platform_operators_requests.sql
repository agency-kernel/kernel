-- Requests to add or remove a platform operator (ADR 029 item 1). A request without a target adds whoever holds an address; one
-- with a target removes that operator. The database holds what no code may loosen: nobody confirms their own request, nobody
-- becomes an operator without a request two platform admins stand behind, and two platform admins always remain.
CREATE TABLE IF NOT EXISTS operator_requests (
  id uuid PRIMARY KEY,
  operator_id uuid REFERENCES platform_operators (id),
  email text NOT NULL CHECK (btrim(email) <> ''),
  role text NOT NULL,
  reason text NOT NULL CHECK (btrim(reason) <> ''),
  requested_by uuid NOT NULL REFERENCES platform_operators (id),
  requested_email text NOT NULL,
  requested_at timestamptz NOT NULL DEFAULT now(),
  lapses_at timestamptz NOT NULL,
  approved_by uuid REFERENCES platform_operators (id),
  approved_email text,
  approved_at timestamptz,
  ended_at timestamptz,
  ended_by uuid REFERENCES platform_operators (id),
  used_at timestamptz,
  CONSTRAINT operator_requests_second CHECK (approved_by IS NULL OR approved_by <> requested_by),
  CONSTRAINT operator_requests_approved CHECK ((approved_by IS NULL) = (approved_at IS NULL)),
  CONSTRAINT operator_requests_ended CHECK ((ended_at IS NULL) = (ended_by IS NULL) AND (ended_at IS NULL OR used_at IS NULL))
);
CREATE INDEX IF NOT EXISTS operator_requests_newest ON operator_requests (requested_at DESC, id DESC);
REVOKE ALL ON operator_requests FROM kernel_app;
GRANT SELECT, INSERT ON operator_requests TO kernel_app;
GRANT UPDATE (approved_by, approved_email, approved_at, lapses_at, ended_at, ended_by, used_at)
  ON operator_requests TO kernel_app;
-- The request an operator came in by, used once. The row of a former operator stays; the same account may be added anew.
ALTER TABLE platform_operators ADD COLUMN IF NOT EXISTS request_id uuid UNIQUE REFERENCES operator_requests (id);
ALTER TABLE platform_operators DROP CONSTRAINT IF EXISTS platform_operators_issuer_subject_key;
CREATE UNIQUE INDEX IF NOT EXISTS platform_operators_one_live ON platform_operators (issuer, subject)
  WHERE removed_at IS NULL;
GRANT INSERT (id, issuer, subject, email, role, request_id) ON platform_operators TO kernel_app;
GRANT UPDATE (removed_at) ON platform_operators TO kernel_app;
-- Everyone but the table's owner adds and removes operators through a request. One at a time, so two removals cannot
-- each count the other's admin as remaining.
CREATE OR REPLACE FUNCTION platform_operators_guard() RETURNS trigger LANGUAGE plpgsql
  SET search_path = pg_catalog, public AS $$
DECLARE r operator_requests;
BEGIN
  IF pg_has_role(current_user, (SELECT relowner FROM pg_class WHERE oid = TG_RELID), 'MEMBER') THEN
    RETURN NEW;
  END IF;
  PERFORM pg_advisory_xact_lock(hashtextextended('platform.operators', 0));
  IF TG_OP = 'INSERT' THEN
    SELECT * INTO r FROM operator_requests WHERE id = NEW.request_id AND operator_id IS NULL
      AND email = NEW.email AND role = NEW.role;
  ELSE
    SELECT * INTO r FROM operator_requests WHERE operator_id = NEW.id AND OLD.removed_at IS NULL
      AND NEW.removed_at IS NOT NULL AND ended_at IS NULL AND used_at IS NULL AND lapses_at > now()
      ORDER BY approved_at DESC NULLS LAST LIMIT 1;
  END IF;
  IF r.id IS NULL OR r.ended_at IS NOT NULL OR r.used_at IS NOT NULL OR r.lapses_at <= now()
    OR NOT EXISTS (SELECT 1 FROM platform_operators o WHERE o.id = r.requested_by AND o.removed_at IS NULL
      AND o.role = 'platform_admin') THEN
    RAISE EXCEPTION 'no valid request for this operator' USING CONSTRAINT = 'platform_operators_request';
  END IF;
  IF (TG_OP = 'INSERT' OR NEW.role = 'platform_admin')
    AND NOT EXISTS (SELECT 1 FROM platform_operators o WHERE o.id = r.approved_by AND o.removed_at IS NULL
      AND o.role = 'platform_admin') THEN
    RAISE EXCEPTION 'no second platform admin confirmed this' USING CONSTRAINT = 'platform_operators_second';
  END IF;
  IF TG_OP = 'UPDATE' AND NEW.role = 'platform_admin' AND (SELECT count(*) FROM platform_operators o
    WHERE o.id <> NEW.id AND o.removed_at IS NULL AND o.role = 'platform_admin') < 2 THEN
    RAISE EXCEPTION 'two platform admins must remain' USING CONSTRAINT = 'platform_operators_two_admins';
  END IF;
  RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION platform_operators_guard() FROM PUBLIC;
DROP TRIGGER IF EXISTS platform_operators_guard ON platform_operators;
CREATE TRIGGER platform_operators_guard BEFORE INSERT OR UPDATE ON platform_operators
  FOR EACH ROW EXECUTE FUNCTION platform_operators_guard();
