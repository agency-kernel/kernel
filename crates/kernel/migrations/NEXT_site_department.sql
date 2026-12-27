-- The department a site is in, read from its postal code (blueprint `coded`, k-school-core). Expand only, nullable, no
-- backfill: a stored site takes it the next time its postal code is sent. Own-schema placements: 9999 adds the column.
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS department text;
