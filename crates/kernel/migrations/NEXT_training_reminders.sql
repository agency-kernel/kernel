-- Since when a person is on the training platform, and the reminders they got (packs/tutoring/blueprints/individual.yaml,
-- ADR 044). Nullable (expand only), no backfill. Own-schema placements: 9999 adds the columns.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS training_since date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS training_reminded_on date;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS training_reminders int8;
