-- A tenant's policy overlay published as config (ADR 004, k-policy-overlay branch 2): each version keeps the admin's
-- reason, who published it and, for a restore, the version it brought back. Expand only: every column is nullable,
-- so the rows written before keep their meaning (no reason kept). Own-schema placements: 9999 adds the columns.
ALTER TABLE access_policies
  ADD COLUMN IF NOT EXISTS reason text,
  ADD COLUMN IF NOT EXISTS published_by uuid,
  ADD COLUMN IF NOT EXISTS restored_from bigint;
