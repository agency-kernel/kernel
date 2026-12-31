-- A background's own picture (k-background-upload, packs/tutoring/blueprints/media_item.yaml): `picture` holds an
-- uploaded file's metadata (ADR 031), and `url` becomes nullable, since a background has one or the other (record rules
-- keep the address on a video).
-- Expand only, schema only: no row is filled here. Own-schema placements: the NOT NULL drop and the column are applied
-- to each placement's table here (9999 adds new columns only after this file, and changes no existing one).
ALTER TABLE media_items ADD COLUMN IF NOT EXISTS picture jsonb;
ALTER TABLE media_items ALTER COLUMN url DROP NOT NULL;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.media_items', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.media_items ADD COLUMN IF NOT EXISTS picture jsonb', s);
      EXECUTE format('ALTER TABLE %I.media_items ALTER COLUMN url DROP NOT NULL', s);
    END IF;
  END LOOP;
END $$;
