-- Site profiles: a lifecycle (lane KD5, G103 slice 2). active -> suspended -> active, active|suspended -> closed.
-- Existing profiles start active (the column's default, as the blueprint declares it); the status values are the
-- CHECK the generator writes. Expand only; 9999 gives own-schema placements the column (with its default) and the
-- CHECK.
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS status text NOT NULL DEFAULT 'active';
ALTER TABLE site_profiles DROP CONSTRAINT IF EXISTS site_profiles_status_values;
ALTER TABLE site_profiles ADD CONSTRAINT site_profiles_status_values CHECK (status IN ('active', 'suspended', 'closed'));
