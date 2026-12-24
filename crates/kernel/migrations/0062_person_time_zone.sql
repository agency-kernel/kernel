-- A person's own time zone (k-reader-time-zone, individual.yaml `time_zone`; messaging.yaml `recipient_time_zone`):
-- a message's times also read in it where it differs from the agency's. Nullable (expand only), no backfill. Own-schema
-- placements: 9999 adds the column.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS time_zone text;
