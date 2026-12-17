-- Hours a week on a pair (x-decimal-field): the first decimal column, an exact numeric of one place, 0 to 40 (the
-- field's rules, checked by the database as by the API). Nullable (expand only), no backfill. Own-schema placements:
-- 9999 adds the column and its check.
ALTER TABLE engagements ADD COLUMN IF NOT EXISTS weekly_hours numeric(18,1) CHECK (weekly_hours BETWEEN 0 AND 40);
