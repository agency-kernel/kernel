-- An erase (ADR 048) leaves no typed reason: the one word that may take its place, and nothing else.
CREATE OR REPLACE FUNCTION assisted_requests_reason() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  RAISE EXCEPTION 'a reason becomes the word of an erase and nothing else' USING CONSTRAINT = 'assisted_requests_reason';
END $$;
REVOKE ALL ON FUNCTION assisted_requests_reason() FROM PUBLIC;
DROP TRIGGER IF EXISTS assisted_requests_reason ON assisted_requests;
CREATE TRIGGER assisted_requests_reason BEFORE UPDATE OF reason ON assisted_requests
  FOR EACH ROW WHEN (NEW.reason <> 'forgotten') EXECUTE FUNCTION assisted_requests_reason();
GRANT UPDATE (reason) ON assisted_requests TO kernel_app;
