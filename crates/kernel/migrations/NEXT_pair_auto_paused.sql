-- A pair paused by itself for want of sessions says so, and is resumed by itself (k-pair-lifecycle). Expand only: the
-- pairs already paused were paused by staff.
ALTER TABLE engagements ADD COLUMN IF NOT EXISTS auto_paused boolean NOT NULL DEFAULT false;
