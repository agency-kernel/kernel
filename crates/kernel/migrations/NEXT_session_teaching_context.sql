-- A session's teaching context (G-PCB-4): its programme, the levels, subjects and specialties it covers (json lists of
-- reference item ids; the kernel checks each id against the writer's view and the item's kind on every write) and
-- the class it is for, on occurrences and on series (a series gives its own to each occurrence it generates). Expand only: nullable columns, no backfill. Series is a plain
-- table, so 9999 gives own-schema placements its columns; occurrences are partitioned in public, so this migration
-- adds theirs to every placement itself.
ALTER TABLE series ADD COLUMN IF NOT EXISTS programme_id uuid;
ALTER TABLE series ADD COLUMN IF NOT EXISTS level_ids jsonb;
ALTER TABLE series ADD COLUMN IF NOT EXISTS subject_ids jsonb;
ALTER TABLE series ADD COLUMN IF NOT EXISTS specialty_ids jsonb;
ALTER TABLE series ADD COLUMN IF NOT EXISTS class_name text;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS programme_id uuid;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS level_ids jsonb;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS subject_ids jsonb;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS specialty_ids jsonb;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS class_name text;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences
        ADD COLUMN IF NOT EXISTS programme_id uuid,
        ADD COLUMN IF NOT EXISTS level_ids jsonb,
        ADD COLUMN IF NOT EXISTS subject_ids jsonb,
        ADD COLUMN IF NOT EXISTS specialty_ids jsonb,
        ADD COLUMN IF NOT EXISTS class_name text', s);
    END IF;
  END LOOP;
END $$;
