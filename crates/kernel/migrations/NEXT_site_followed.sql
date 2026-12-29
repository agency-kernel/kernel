-- The member of staff who follows a site (k-school-core). Expand only, nullable, no backfill. Own-schema placements: 9999
-- adds the columns.
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS managed_by uuid;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS managed_by_label text;
