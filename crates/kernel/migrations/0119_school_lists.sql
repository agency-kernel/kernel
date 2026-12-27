-- A contact's function, a school's priority network and sector from the agency's own option lists, and how its weeks go
-- (k-school-core; ADR 035). Expand only, nullable, no backfill. Own-schema placements: 9999 adds the columns.
ALTER TABLE site_contacts ADD COLUMN IF NOT EXISTS function_id uuid;
ALTER TABLE site_contacts ADD COLUMN IF NOT EXISTS function_label text;
ALTER TABLE site_contacts ADD COLUMN IF NOT EXISTS function_code text;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS priority_network_id uuid;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS priority_network_label text;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS priority_network_code text;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS sector_id uuid;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS sector_label text;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS sector_code text;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS calendar_type text CHECK (calendar_type IN ('none', 'weekly', 'ab'));
-- Sessions may be entered up to a year late (it was 60 days): wider bounds, so every stored value stays right.
ALTER TABLE site_profiles DROP CONSTRAINT IF EXISTS site_profiles_backdating_days_check;
ALTER TABLE site_profiles ADD CONSTRAINT site_profiles_backdating_days_check CHECK (backdating_days BETWEEN 0 AND 365);
