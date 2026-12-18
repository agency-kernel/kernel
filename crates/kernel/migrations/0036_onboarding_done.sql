-- The onboarding steps done as keys on a person (G-PCA-5): a stored generated jsonb object, one bool per step, from
-- the step dates (a text cast: jsonb_build_object is not immutable). Expand only: a generated column, no backfill.
-- 9999's placement loop would add a generated column as a default, so own-schema placements get it here.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS onboarding_done jsonb GENERATED ALWAYS AS (('{' || '"info_meeting":' || CASE WHEN (info_meeting_on IS NOT NULL) THEN 'true' ELSE 'false' END || ',' || '"rules":' || CASE WHEN (rules_accepted_on IS NOT NULL) THEN 'true' ELSE 'false' END || ',' || '"record":' || CASE WHEN (record_validated_on IS NOT NULL) THEN 'true' ELSE 'false' END || ',' || '"contract":' || CASE WHEN (contract_signed_on IS NOT NULL) THEN 'true' ELSE 'false' END || ',' || '"certificate":' || CASE WHEN (certificate_on IS NOT NULL) THEN 'true' ELSE 'false' END || '}')::jsonb) STORED;
DO $$
DECLARE s text;
BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM public.tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL
             AND to_regclass(format('%I.individuals', schema_name)) IS NOT NULL LOOP
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS onboarding_done jsonb GENERATED ALWAYS AS ((''{'' || ''"info_meeting":'' || CASE WHEN (info_meeting_on IS NOT NULL) THEN ''true'' ELSE ''false'' END || '','' || ''"rules":'' || CASE WHEN (rules_accepted_on IS NOT NULL) THEN ''true'' ELSE ''false'' END || '','' || ''"record":'' || CASE WHEN (record_validated_on IS NOT NULL) THEN ''true'' ELSE ''false'' END || '','' || ''"contract":'' || CASE WHEN (contract_signed_on IS NOT NULL) THEN ''true'' ELSE ''false'' END || '','' || ''"certificate":'' || CASE WHEN (certificate_on IS NOT NULL) THEN ''true'' ELSE ''false'' END || ''}'')::jsonb) STORED', s);
  END LOOP;
END $$;
