-- A generated publish reason (ADR 029 amendment of 23 Dec): `config_snapshots.reason_generated` is true when the
-- kernel wrote the reason (a tenant publish of low- and medium-risk changes without one). Expand only: added with a
-- default that stays, so every version published before reads as typed (it was), and so the previous image, which
-- runs on this schema during a rolling deploy (docs/deploy.md) and never names the column, still publishes and
-- restores. Own-schema placements get the column here too (9999 adds only nullable or defaulted columns).
DO $$ DECLARE t text; BEGIN
  FOREACH t IN ARRAY ARRAY['public'] || ARRAY(SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL) LOOP
    IF to_regclass(format('%I.config_snapshots', t)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.config_snapshots ADD COLUMN IF NOT EXISTS reason_generated boolean NOT NULL DEFAULT false', t);
    END IF;
  END LOOP;
END $$;
