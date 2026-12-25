-- Assisted access (crates/kernel/src/assisted/mod.rs, ASSISTED_SQL).
-- One member asks to see what another member sees, for a short time and only to read. The database holds what no code may
-- loosen: nobody but the person asked answers, nobody asks themselves, and it never lasts longer than was asked for.
CREATE TABLE IF NOT EXISTS assisted_requests (
  id uuid PRIMARY KEY,
  tenant_id uuid NOT NULL,
  helper_id uuid NOT NULL,
  helper_role text NOT NULL,
  person_id uuid NOT NULL,
  reason text NOT NULL CHECK (btrim(reason) <> ''),
  minutes integer NOT NULL CHECK (minutes BETWEEN 1 AND 30),
  asked_at timestamptz NOT NULL DEFAULT now(),
  lapses_at timestamptz NOT NULL,
  answered_at timestamptz,
  answered_by uuid,
  accepted boolean,
  ends_at timestamptz,
  ended_at timestamptz,
  ended_by uuid,
  CONSTRAINT assisted_requests_two_people CHECK (helper_id <> person_id),
  CONSTRAINT assisted_requests_answer CHECK ((answered_at IS NULL) = (accepted IS NULL)
    AND (answered_at IS NULL) = (answered_by IS NULL) AND (answered_at IS NULL OR answered_at <= lapses_at)),
  CONSTRAINT assisted_requests_answered_by CHECK (answered_by IS NULL OR answered_by = person_id),
  CONSTRAINT assisted_requests_window CHECK ((ends_at IS NOT NULL) = (accepted IS TRUE)
    AND (ends_at IS NULL OR ends_at <= answered_at + make_interval(mins => minutes))),
  CONSTRAINT assisted_requests_ended CHECK ((ended_at IS NULL) = (ended_by IS NULL)
    AND (ended_by IS NULL OR ended_by IN (helper_id, person_id)))
);
CREATE INDEX IF NOT EXISTS assisted_requests_person ON assisted_requests (tenant_id, person_id, asked_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS assisted_requests_helper ON assisted_requests (tenant_id, helper_id, asked_at DESC, id DESC);
-- Who last changed the birth date of a record, and who last took a dated record off a person.
CREATE INDEX IF NOT EXISTS audit_log_birth_date ON audit_log (tenant_id, object, at DESC, id DESC)
  WHERE action = 'assisted.birth_date';
CREATE INDEX IF NOT EXISTS audit_log_record_off ON audit_log (tenant_id, (to_value ->> 'person'), object, at DESC, id DESC)
  WHERE action = 'assisted.record_off';
SELECT kernel_protect('assisted_requests');
REVOKE ALL ON assisted_requests FROM kernel_app;
GRANT SELECT, INSERT ON assisted_requests TO kernel_app;
GRANT UPDATE (answered_at, answered_by, accepted, ends_at, ended_at, ended_by) ON assisted_requests TO kernel_app;
