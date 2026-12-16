-- A partner's department (G131): a district, county or department code, as a person's (0014). Nullable (expand only),
-- no backfill. Own-schema placements: 9999 adds the column.
ALTER TABLE partners ADD COLUMN IF NOT EXISTS department text;
