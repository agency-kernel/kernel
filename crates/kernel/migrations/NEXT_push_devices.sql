-- Push devices (ADR 045): a device is a contact point of channel `push`, registered by the person signed in on it.
-- Its platform and when it last registered; none on other channels. Own-schema placements: 9999 adds the columns.
ALTER TABLE contact_points ADD COLUMN IF NOT EXISTS platform text;
ALTER TABLE contact_points ADD COLUMN IF NOT EXISTS seen_at timestamptz;
