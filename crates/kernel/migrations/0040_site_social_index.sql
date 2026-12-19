-- A school's social position index and whether it lies in an official priority neighbourhood (G103,
-- site_profile.yaml). Nullable (expand only), no backfill. Own-schema placements: 9999 adds the columns and the check.
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS social_index numeric(18,1) CHECK (social_index BETWEEN 0 AND 300);
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS priority_neighbourhood boolean;
