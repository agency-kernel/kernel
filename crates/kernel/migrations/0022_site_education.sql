-- Site profiles: school details (lane KD5, G103). What kind of school a site is, where prospection stands, the year's
-- targets, how late sessions may be entered, renewal, homework scheme, boarding, involvement and how the relationship
-- goes. Expand only: nullable columns; each rule is the CHECK the generator writes for it. Site profiles are a plain
-- table: 9999 gives own-schema placements the columns.
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS school_type text CHECK (school_type IN ('primary', 'lower_secondary', 'upper_secondary', 'vocational', 'other'));
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS prospection_status text CHECK (prospection_status IN ('none', 'contacted', 'meeting_planned', 'partner', 'declined'));
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS next_prospect_meeting date;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS target_volunteers int8 CHECK (target_volunteers BETWEEN 0 AND 1000);
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS target_pupils int8 CHECK (target_pupils BETWEEN 0 AND 1000);
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS target_service_volunteers int8 CHECK (target_service_volunteers BETWEEN 0 AND 1000);
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS backdating_days int8 CHECK (backdating_days BETWEEN 0 AND 60);
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS renewal_next_year boolean;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS homework_scheme boolean;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS boarding boolean;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS involvement_level int8 CHECK (involvement_level BETWEEN 1 AND 5);
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS relationship_quality text CHECK (relationship_quality IN ('good', 'average', 'difficult'));
