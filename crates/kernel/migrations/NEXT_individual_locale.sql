-- A person's language (x-locale-per-person): the language messages reach them in, read by the dispatcher through
-- the pack's `recipient_locale`. Nullable (expand only; null reads the pack's default language), no backfill.
-- One of the pack's languages (the field's closed list). Own-schema placements: 9999 adds the column and its check.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS locale text CHECK (locale IN ('en', 'fr'));
