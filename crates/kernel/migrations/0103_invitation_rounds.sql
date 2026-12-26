-- Invitations sent by message (f-invites-email: packs/tutoring/blueprints/invitation.yaml): which welcome is used, how
-- many times it was sent (only the newest link works) and for how long. Expand only: an invitation already sent is in
-- round 1, which a link without a round means; own-schema placements get the columns from the placement upgrade.
ALTER TABLE invitations ADD COLUMN IF NOT EXISTS kind text;
ALTER TABLE invitations DROP CONSTRAINT IF EXISTS invitations_kind_check;
ALTER TABLE invitations ADD CONSTRAINT invitations_kind_check CHECK (kind IN ('online', 'on_site', 'family', 'volunteer', 'staff'));
ALTER TABLE invitations ADD COLUMN IF NOT EXISTS round int8 NOT NULL DEFAULT 1;
ALTER TABLE invitations ADD COLUMN IF NOT EXISTS valid_hours int8 NOT NULL DEFAULT 0;
