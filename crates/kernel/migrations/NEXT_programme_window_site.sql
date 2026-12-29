-- A programme's window for the whole agency (k-programme-window-site, packs/tutoring/blueprints/availability.yaml):
-- `site_id` becomes nullable (a record rule keeps it required on a person's window), and the read-model label
-- `programme_roles` copies the programme's `roles`, which the access policies follow for a window with no site.
-- Expand only, schema only (GT12): no row is filled here. Every existing window names a site (the column was NOT NULL),
-- and the policies read the copy only on a window with none; the kernel fills it on create and on a programme's
-- change. Own-schema placements: the NOT NULL drop and the column are applied to each placement's table here (9999
-- adds new columns only after this file, and changes no existing one).
ALTER TABLE availabilities ADD COLUMN IF NOT EXISTS programme_roles jsonb;
ALTER TABLE availabilities ALTER COLUMN site_id DROP NOT NULL;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.availabilities', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.availabilities ADD COLUMN IF NOT EXISTS programme_roles jsonb', s);
      EXECUTE format('ALTER TABLE %I.availabilities ALTER COLUMN site_id DROP NOT NULL', s);
    END IF;
  END LOOP;
END $$;
