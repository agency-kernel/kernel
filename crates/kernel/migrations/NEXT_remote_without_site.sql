-- A remote pair needs no site (packs/tutoring/blueprints/{proposal,engagement}.yaml): `site_id` becomes nullable on
-- proposals and engagements; a record rule still requires it in person. Expand only, no backfill: every existing row
-- has a site. Own-schema placements: the NOT NULL drop is applied to each placement's table here (9999 does not
-- change existing columns); no index changes, so the placement function stays as it is.
ALTER TABLE proposals ALTER COLUMN site_id DROP NOT NULL;
ALTER TABLE engagements ALTER COLUMN site_id DROP NOT NULL;
DO $$ DECLARE s text; t text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    FOREACH t IN ARRAY ARRAY['proposals', 'engagements'] LOOP
      IF to_regclass(format('%I.%I', s, t)) IS NOT NULL THEN
        EXECUTE format('ALTER TABLE %I.%I ALTER COLUMN site_id DROP NOT NULL', s, t);
      END IF;
    END LOOP;
  END LOOP;
END $$;
