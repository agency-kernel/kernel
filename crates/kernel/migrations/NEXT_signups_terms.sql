-- Account type and terms on a sign-up request (f-self-signup, packs/tutoring/blueprints/signup.yaml): the account the
-- person asks for (parent, or tutor with a remote or in-person track), the terms version they accepted and when.
-- Expand only: each NOT NULL column is added with a default, so any request filed before keeps a value (a parent,
-- terms '' accepted when it was filed), then the default is dropped (the kernel always sets them). Own-schema
-- placements get the same columns here (9999 adds only nullable or defaulted columns).
DO $$ DECLARE s text; t text; BEGIN
  FOREACH t IN ARRAY ARRAY['public'] || ARRAY(SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL) LOOP
    IF to_regclass(format('%I.signups', t)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.signups ADD COLUMN IF NOT EXISTS account_type text NOT NULL DEFAULT ''parent'' CHECK (account_type IN (''parent'', ''tutor''))', t);
      EXECUTE format('ALTER TABLE %I.signups ADD COLUMN IF NOT EXISTS track text CHECK (track IN (''remote'', ''in_person''))', t);
      EXECUTE format('ALTER TABLE %I.signups ADD COLUMN IF NOT EXISTS terms_version text NOT NULL DEFAULT ''''', t);
      EXECUTE format('ALTER TABLE %I.signups ADD COLUMN IF NOT EXISTS terms_accepted_at timestamptz NOT NULL DEFAULT now()', t);
      EXECUTE format('ALTER TABLE %I.signups ALTER COLUMN account_type DROP DEFAULT, ALTER COLUMN terms_version DROP DEFAULT, ALTER COLUMN terms_accepted_at DROP DEFAULT', t);
    END IF;
  END LOOP;
END $$;
