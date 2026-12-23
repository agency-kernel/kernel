-- What a person answers when they join (packs/tutoring/blueprints/individual.yaml): professional situation, employer,
-- sector, establishment, curriculum, preferred sites, a second contact, the partner or club they come through; why they
-- left, from a list; an engagement end agreed instead of a length; and the label copies the kernel keeps (H8). Nullable (expand only), no backfill. The reference items gain the kinds these
-- lists use: the check widens. Own-schema placements: 9999 adds the columns and brings the checks in line with public.
ALTER TABLE ref_items DROP CONSTRAINT IF EXISTS ref_items_kind_check;
ALTER TABLE ref_items ADD CONSTRAINT ref_items_kind_check CHECK (kind IN ('subject', 'level', 'specialty', 'activity_type', 'activity', 'sport', 'theme', 'event_type', 'situation', 'employer', 'sector', 'establishment', 'curriculum', 'exit_reason'));
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS situation_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS employer_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS employer_other text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS sector_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS establishment_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS establishment_other text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS establishment_department text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS curriculum_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS wish_site_ids jsonb;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS second_contact_name text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS second_contact_link text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS second_contact_email text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS second_contact_phone text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS partner_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS club_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS situation_label text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS situation_code text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS employer_label text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS sector_label text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS establishment_label text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS curriculum_label text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS partner_label text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS club_label text;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS exit_reason_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS engagement_custom_end_on date;
-- `engagement_ends_on` follows the agreed end. Its expression is replaced in place (the table is rewritten once), here
-- and in each own-schema placement: 9999 adds columns but never changes an expression.
ALTER TABLE individuals ALTER COLUMN engagement_ends_on SET EXPRESSION AS ((CASE WHEN (engagement_custom_end_on IS NOT NULL) THEN engagement_custom_end_on ELSE (CASE WHEN ((engagement_starts_on IS NULL) OR (engagement_months IS NULL)) THEN NULL ELSE ((engagement_starts_on + make_interval(months => engagement_months::int))::date) END) END));
DO $$
DECLARE s text;
BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM public.tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL
             AND to_regclass(format('%I.individuals', schema_name)) IS NOT NULL LOOP
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS engagement_custom_end_on date', s);
    EXECUTE format('ALTER TABLE %I.individuals ALTER COLUMN engagement_ends_on SET EXPRESSION AS ((CASE WHEN (engagement_custom_end_on IS NOT NULL) THEN engagement_custom_end_on ELSE (CASE WHEN ((engagement_starts_on IS NULL) OR (engagement_months IS NULL)) THEN NULL ELSE ((engagement_starts_on + make_interval(months => engagement_months::int))::date) END) END))', s);
  END LOOP;
END $$;
