-- The people profile (D1, lane KD1): identity, contact (internal: field masks), follow-up, engagement, onboarding and
-- notes on `individual`, two computed columns (the engagement's end, onboarding steps done) and the statuses
-- pre_registered and suspended. Nullable or generated (expand only); the status check widens. Idempotent (IF NOT
-- EXISTS, DROP ... IF EXISTS). Own-schema placements get the same statements here: 9999 would add a generated column
-- as a plain column with its expression as a default, and its CHECK resync follows public's widened status check.
ALTER TABLE individuals DROP CONSTRAINT IF EXISTS individuals_status_check;
ALTER TABLE individuals ADD CONSTRAINT individuals_status_check CHECK (status IN ('pre_registered', 'active', 'suspended', 'archived'));
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS gender text CHECK (gender IN ('female', 'male', 'other', 'undisclosed'));
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS birth_date date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS email text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS phone text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS address_line text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS postal_code text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS city text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS department text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS managed_by uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS modes jsonb CHECK (jsonb_typeof(modes) = 'array' AND modes <@ '["in_person", "remote"]'::jsonb);
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS volunteer_roles jsonb CHECK (jsonb_typeof(volunteer_roles) = 'array' AND volunteer_roles <@ '["teacher", "civic_service", "other"]'::jsonb);
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS entered_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS exited_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS exit_reason text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS engagement_starts_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS engagement_months int8 CHECK (engagement_months BETWEEN 1 AND 24);
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS hours_target int8 CHECK (hours_target BETWEEN 0 AND 2000);
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS info_meeting_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS rules_accepted_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS record_validated_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS contract_signed_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS certificate_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS notes text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS managed_by_label text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS engagement_ends_on date GENERATED ALWAYS AS ((CASE WHEN ((engagement_starts_on IS NULL) OR (engagement_months IS NULL)) THEN NULL ELSE ((engagement_starts_on + make_interval(months => engagement_months::int))::date) END)) STORED;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS onboarding_steps int8 GENERATED ALWAYS AS ((((((CASE WHEN (info_meeting_on IS NOT NULL) THEN 1 ELSE 0 END) + (CASE WHEN (rules_accepted_on IS NOT NULL) THEN 1 ELSE 0 END)) + (CASE WHEN (record_validated_on IS NOT NULL) THEN 1 ELSE 0 END)) + (CASE WHEN (contract_signed_on IS NOT NULL) THEN 1 ELSE 0 END)) + (CASE WHEN (certificate_on IS NOT NULL) THEN 1 ELSE 0 END))) STORED;
DO $$
DECLARE s text;
BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM public.tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL
             AND to_regclass(format('%I.individuals', schema_name)) IS NOT NULL LOOP
    EXECUTE format('ALTER TABLE %I.individuals DROP CONSTRAINT IF EXISTS individuals_status_check', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD CONSTRAINT individuals_status_check CHECK (status IN (''pre_registered'', ''active'', ''suspended'', ''archived''))', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS gender text CHECK (gender IN (''female'', ''male'', ''other'', ''undisclosed''))', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS birth_date date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS email text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS phone text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS address_line text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS postal_code text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS city text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS department text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS managed_by uuid', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS modes jsonb CHECK (jsonb_typeof(modes) = ''array'' AND modes <@ ''["in_person", "remote"]''::jsonb)', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS volunteer_roles jsonb CHECK (jsonb_typeof(volunteer_roles) = ''array'' AND volunteer_roles <@ ''["teacher", "civic_service", "other"]''::jsonb)', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS entered_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS exited_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS exit_reason text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS engagement_starts_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS engagement_months int8 CHECK (engagement_months BETWEEN 1 AND 24)', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS hours_target int8 CHECK (hours_target BETWEEN 0 AND 2000)', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS info_meeting_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS rules_accepted_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS record_validated_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS contract_signed_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS certificate_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS notes text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS managed_by_label text', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS engagement_ends_on date GENERATED ALWAYS AS ((CASE WHEN ((engagement_starts_on IS NULL) OR (engagement_months IS NULL)) THEN NULL ELSE ((engagement_starts_on + make_interval(months => engagement_months::int))::date) END)) STORED', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS onboarding_steps int8 GENERATED ALWAYS AS ((((((CASE WHEN (info_meeting_on IS NOT NULL) THEN 1 ELSE 0 END) + (CASE WHEN (rules_accepted_on IS NOT NULL) THEN 1 ELSE 0 END)) + (CASE WHEN (record_validated_on IS NOT NULL) THEN 1 ELSE 0 END)) + (CASE WHEN (contract_signed_on IS NOT NULL) THEN 1 ELSE 0 END)) + (CASE WHEN (certificate_on IS NOT NULL) THEN 1 ELSE 0 END))) STORED', s);
  END LOOP;
END $$;
