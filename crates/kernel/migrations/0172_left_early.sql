-- Whoever left before the end of their engagement (packs/tutoring/blueprints/individual.yaml `left_early`). Expand only:
-- a stored computed column, so adding it rewrites the table once. 9999's placement loop would add it as a default, so
-- own-schema placements get it here.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS left_early boolean GENERATED ALWAYS AS (((exited_on IS NOT NULL) AND (CASE WHEN (engagement_custom_end_on IS NOT NULL) THEN (exited_on < engagement_custom_end_on) ELSE (CASE WHEN ((engagement_starts_on IS NOT NULL) AND (engagement_months IS NOT NULL)) THEN (exited_on < ((engagement_starts_on + make_interval(months => engagement_months::int))::date)) ELSE false END) END))) STORED;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.individuals', s)) IS NOT NULL THEN
      EXECUTE format($add$ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS left_early boolean GENERATED ALWAYS AS (((exited_on IS NOT NULL) AND (CASE WHEN (engagement_custom_end_on IS NOT NULL) THEN (exited_on < engagement_custom_end_on) ELSE (CASE WHEN ((engagement_starts_on IS NOT NULL) AND (engagement_months IS NOT NULL)) THEN (exited_on < ((engagement_starts_on + make_interval(months => engagement_months::int))::date)) ELSE false END) END))) STORED$add$, s);
    END IF;
  END LOOP;
END $$;
